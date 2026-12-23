//! 22/12: the drawn pad's tab: off it is not there, and on it changes the
//! file as it says, in a folder of the test's own.

use std::path::PathBuf;

use larp_gpu::menu::{self, Hit};

use super::super::inicio::{enter, enter_group, screen_groups, tab_beside, tab_name, tab_named};
use super::super::{CONTROL_TAB, LEFT, MODS_TAB, NEXT_PAGE, State, TABS, act_on, file, lines_of, pointer_act, screen_of};
use super::*;

/// The tab on for this thread until the end of the test.
struct On;

impl On {
    fn new() -> On {
        FORCED.set(Some(true));
        On
    }
}

impl Drop for On {
    fn drop(&mut self) {
        FORCED.set(None);
    }
}

fn state_in(name: &str, bindings: Option<&str>) -> (State, PathBuf) {
    let dir = std::env::temp_dir().join(format!("larp-meu-controle-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let opts = larp_game::settings::SETTINGS
        .iter()
        .map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
        .collect();
    let mut menu = super::super::Menu::default();
    menu.open = true;
    menu.my_pad.file = Some(dir.join("bindings.ini"));
    menu.my_pad.by_hand = true;
    if let Some(text) = bindings {
        std::fs::write(dir.join("bindings.ini"), text).unwrap();
    }
    let s = State { path: dir.join("settings.ini"), file: file::File::parse(""), opts, menu, manager: None, live: true, applied: true, unread: false };
    (s, dir)
}

fn file_text(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("bindings.ini")).unwrap_or_default()
}

fn press(s: &mut State, act: u32) {
    let _ = act_on(s, act);
}

fn to_row(s: &mut State, row: Row) {
    s.menu.cursor[MY_PAD_TAB] = s.menu.my_pad.rows().iter().position(|r| *r == row).unwrap();
}

/// The item of the open list whose words are `words`, taken as a click does.
fn take(s: &mut State, words: &str) {
    let list = s.menu.list.as_ref().expect("a list is open");
    let at = list.items.iter().position(|i| i == words).unwrap_or_else(|| panic!("{words} in {:?}", list.items));
    assert!(pointer_act(s, Hit::List(at)));
}

fn choose(s: &mut State, part: &str) {
    s.menu.my_pad.set_part(part);
    to_row(s, Row::Part);
    press(s, CONFIRM);
}

/// Without the switch the menu has the tabs, the groups and the order it had.
#[test]
fn off_the_menu_is_as_it_was() {
    FORCED.set(Some(false));
    let (mut s, dir) = state_in("desligado", None);
    let groups = screen_groups();
    assert_eq!(groups[2].tabs, [2, 3, 4]);
    assert!(groups.iter().all(|g| !g.tabs.contains(&MY_PAD_TAB)));
    let mut at = MODS_TAB;
    for _ in 0..TABS.len() * 2 {
        at = tab_beside(at, true);
        assert_ne!(at, MY_PAD_TAB);
    }
    enter_group(&mut s, 2);
    assert_eq!(s.menu.tab, CONTROL_TAB, "the group opens on the tab it did");
    assert_eq!(tab_named("my_pad"), None, "nor by the file");
    s.menu.query = text("menu.tab.my_pad").to_owned();
    enter(&mut s, super::super::SEARCH_TAB);
    assert!(!format!("{:?}", s.menu.results).contains(&format!("Tab({MY_PAD_TAB})")), "nor by the search");
    assert_eq!(screen_of(&s).drawing, None);
    assert!(!dir.join("bindings.ini").exists());
    FORCED.set(None);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn on_it_is_the_first_of_the_controls() {
    let _on = On::new();
    let (mut s, dir) = state_in("ligado", None);
    enter_group(&mut s, 2);
    assert_eq!(s.menu.tab, MY_PAD_TAB);
    press(&mut s, NEXT_PAGE);
    assert_eq!(s.menu.tab, CONTROL_TAB);
    assert_eq!((tab_named("my_pad"), tab_name(MY_PAD_TAB)), (Some(MY_PAD_TAB), Some("my_pad")));
    assert!(!dir.join("bindings.ini").exists(), "looked at, nothing is written");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_button_in_use_is_asked_about_and_the_exchange_can_be_undone() {
    let _on = On::new();
    let (mut s, dir) = state_in("troca", None);
    enter(&mut s, MY_PAD_TAB);
    let jump = text("my_pad.a.foot.a").to_owned();
    choose(&mut s, "RB");
    take(&mut s, &jump);
    assert!(s.menu.note.as_ref().is_some_and(|n| n.contains(&jump)), "{:?}", s.menu.note);
    assert_eq!(file_text(&dir), "", "asked first");
    press(&mut s, CONFIRM);
    assert_eq!(s.menu.my_pad.map.does(FOOT, "RB"), ["A"]);
    assert_eq!(s.menu.my_pad.map.does(FOOT, "A"), ["RB"]);
    assert_eq!(Map::read(&file_text(&dir)).does(FOOT, "A"), ["RB"]);
    to_row(&mut s, Row::Undo);
    press(&mut s, CONFIRM);
    assert!(Map::read(&file_text(&dir)).is_default());
    // Cancelled, nothing changes.
    choose(&mut s, "RB");
    take(&mut s, &jump);
    take(&mut s, text("my_pad.cancel"));
    assert!(s.menu.my_pad.map.is_default() && s.menu.list.is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_is_needed_keeps_its_button_and_the_seats_are_apart() {
    let _on = On::new();
    let (mut s, dir) = state_in("essencial", None);
    enter(&mut s, MY_PAD_TAB);
    choose(&mut s, "Menu");
    take(&mut s, text("my_pad.a.foot.x"));
    take(&mut s, text("my_pad.both"));
    assert!(s.menu.my_pad.map.is_default(), "pausing would have no button");
    assert!(s.menu.note.is_some());
    to_row(&mut s, Row::Seat);
    press(&mut s, RIGHT);
    choose(&mut s, "RB");
    take(&mut s, text("my_pad.a.car.ls"));
    take(&mut s, text("my_pad.swap"));
    let map = &s.menu.my_pad.map;
    assert_eq!((map.does(1, "RB"), map.does(FOOT, "RB"), map.does(2, "RB")), (vec!["LS"], vec!["RB"], vec!["RB"]));
    press(&mut s, DEFAULT);
    assert!(s.menu.my_pad.map.is_default(), "the part back, with the one it was changed with");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_key_is_changed_and_a_reserved_one_cannot_be() {
    let _on = On::new();
    let (mut s, dir) = state_in("teclas", None);
    s.menu.my_pad.model = MODELS.len() - 1;
    enter(&mut s, MY_PAD_TAB);
    choose(&mut s, "Q");
    take(&mut s, text("my_pad.a.foot.a"));
    take(&mut s, text("my_pad.this_only"));
    assert!(s.menu.my_pad.map.is_default(), "cover would have no key");
    choose(&mut s, "Q");
    take(&mut s, text("my_pad.a.foot.a"));
    take(&mut s, text("my_pad.swap"));
    assert!(file_text(&dir).contains("A = Q, Enter\r\n") && file_text(&dir).contains("RB = Space\r\n"), "{}", file_text(&dir));
    for reserved in ["F6", "F9", "F10", "F12"] {
        assert!(!s.menu.my_pad.pickable().iter().any(|k| k == reserved), "{reserved}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_changed_outside_is_kept_and_a_broken_file_is_not_written_over() {
    let _on = On::new();
    let (mut s, dir) = state_in("fora", None);
    enter(&mut s, MY_PAD_TAB);
    // The launcher wrote meanwhile.
    std::fs::write(dir.join("bindings.ini"), "[foot]\r\nA = X\r\n[pad]\r\nX = Y\r\nY = X\r\n").unwrap();
    to_row(&mut s, Row::Sticks);
    press(&mut s, RIGHT);
    let text_now = file_text(&dir);
    assert!(text_now.contains("X = Y\r\n") && text_now.contains("Sticks = swapped"), "{text_now}");
    assert!(std::fs::read_to_string(dir.join("bindings.ini.bak")).unwrap().contains("X = Y"), "the one before is beside it");
    // Not text: said, and left as it is.
    std::fs::write(dir.join("bindings.ini"), [0xFF, 0xFE, 0x00, 0xD8]).unwrap();
    press(&mut s, LEFT);
    assert_eq!(std::fs::read(dir.join("bindings.ini")).unwrap(), [0xFF, 0xFE, 0x00, 0xD8]);
    assert!(s.menu.my_pad.unread && note(&s).is_some());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_ready_made_map_is_applied_and_named() {
    let _on = On::new();
    let (mut s, dir) = state_in("prontas", None);
    enter(&mut s, MY_PAD_TAB);
    for name in ["canhoto", "tiro_cima", "padrao"] {
        to_row(&mut s, Row::Ready);
        press(&mut s, CONFIRM);
        take(&mut s, text(&format!("my_pad.ready.{name}")));
        let (lines, at) = lines_of(&s);
        assert_eq!(lines[at].value, text(&format!("my_pad.ready.{name}")));
    }
    choose(&mut s, "LP1");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_part_pressed_is_the_one_chosen_once_all_was_let_go() {
    let _on = On::new();
    let (mut s, dir) = state_in("apertar", None);
    enter(&mut s, MY_PAD_TAB);
    let t0 = Instant::now();
    let hold = |s: &mut State, pad: &[&'static str], ms: u64| {
        *HELD.lock().unwrap() = Down { pad: pad.to_vec(), keys: Vec::new() };
        poll(s, t0 + Duration::from_millis(ms), 0)
    };
    to_row(&mut s, Row::Press);
    hold(&mut s, &["A"], 0);
    press(&mut s, CONFIRM);
    assert!(listening(&s));
    hold(&mut s, &["A"], 8);
    assert!(listening(&s), "the A that asked for it is still held");
    hold(&mut s, &[], 16);
    assert!(hold(&mut s, &["LT"], 24));
    assert!(s.menu.my_pad.held("LT"), "lit");
    assert!(listening(&s) && s.menu.list.is_none(), "not before it is let go: held, it would act on the list");
    assert!(hold(&mut s, &[], 32));
    assert!(!listening(&s));
    assert_eq!(s.menu.my_pad.part(), "LT");
    assert!(s.menu.list.is_some(), "with what it may do open");
    set_list(&mut s, None);
    // Two at once: out of it, for who has only the pad.
    to_row(&mut s, Row::Press);
    press(&mut s, CONFIRM);
    hold(&mut s, &[], 40);
    hold(&mut s, &["LB"], 48);
    assert!(hold(&mut s, &["LB", "RB"], 56));
    assert!(!listening(&s) && s.menu.list.is_none());
    assert_eq!((s.menu.my_pad.part(), s.menu.note.as_deref()), ("LT", Some(text("my_pad.cancelled"))));
    // Nor does a key do, and Esc leaves at once.
    to_row(&mut s, Row::Press);
    press(&mut s, CONFIRM);
    hold(&mut s, &[], 64);
    hold_keys(&mut s, t0, &[0x1B], 72);
    assert!(!listening(&s) && s.menu.list.is_none());
    to_row(&mut s, Row::Press);
    hold(&mut s, &[], 32);
    press(&mut s, CONFIRM);
    hold(&mut s, &[], 40);
    hold(&mut s, &[], 60_000);
    assert!(!listening(&s), "it never waits for ever");
    // The keyboard: a letter without a place in the engine's table, a side
    // button of the mouse, AltGr (which Windows gives as two), Esc let go
    // soon; held, Esc leaves.
    s.menu.my_pad.model = MODELS.len() - 1;
    let mut ms = 70_000;
    let mut tap = |s: &mut State, keys: &[u8], long: u64| {
        s.menu.my_pad.listens = Some(Listens { until: t0 + Duration::from_secs(3_600), armed: false, part: None });
        let none: &[u8] = &[];
        for (keys, after) in [(none, 8), (keys, 8), (keys, long), (none, 8)] {
            ms += after;
            hold_keys(s, t0, keys, ms);
        }
        let open = s.menu.list.is_some();
        set_list(s, None);
        open.then(|| s.menu.my_pad.part().to_owned())
    };
    for (codes, part) in [(&b"N"[..], "N"), (&b"O"[..], "O"), (&[0xA2, 0xA5][..], "RAlt"), (&[0x1B][..], "Esc"), (&[0xA0][..], "LShift"), (&[5][..], "Mouse4")] {
        assert_eq!(tap(&mut s, codes, 100).as_deref(), Some(part));
    }
    assert_eq!(tap(&mut s, &[0x1B], 1_000), None);
    assert_eq!(tap(&mut s, b"QW", 100), None, "two keys");
    left(&mut s);
    let _ = std::fs::remove_dir_all(dir);
}

fn hold_keys(s: &mut State, t0: Instant, keys: &[u8], ms: u64) {
    *HELD.lock().unwrap() = Down { pad: Vec::new(), keys: keys.to_vec() };
    poll(s, t0 + Duration::from_millis(ms), 0);
}

/// A change on one seat that would leave another without the pause is
/// refused, by any way: here the car's own line for the key it had.
#[test]
fn a_change_on_foot_never_takes_the_pause_from_the_car() {
    let _on = On::new();
    let (mut s, dir) = state_in("pausa-do-carro", Some("[foot]\r\nA = Space\r\nMenu = Esc, G\r\n[car]\r\nLS = G\r\n"));
    s.menu.my_pad.model = MODELS.len() - 1;
    enter(&mut s, MY_PAD_TAB);
    let before = file_text(&dir);
    choose(&mut s, "Esc");
    take(&mut s, text("my_pad.a.foot.a"));
    take(&mut s, text("my_pad.this_only"));
    assert_eq!(file_text(&dir), before, "on foot G would still pause, in the car nothing would");
    assert_eq!(s.menu.note, Some(format("my_pad.lost_key", &[&text("my_pad.a.foot.menu"), &text("my_pad.seat.car")])));
    // Changed over it is done: the pause goes with the key given back.
    choose(&mut s, "Esc");
    take(&mut s, text("my_pad.a.foot.a"));
    take(&mut s, text("my_pad.swap"));
    assert_ne!(file_text(&dir), before);
    assert_eq!(std::fs::read_to_string(dir.join("bindings.ini.original")).unwrap(), before, "the player's own file is kept");
    choose(&mut s, "Q");
    take(&mut s, text("my_pad.a.foot.rb"));
    assert_eq!(std::fs::read_to_string(dir.join("bindings.ini.original")).unwrap(), before, "and never written again");
    assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|f| !f.file_name().to_string_lossy().ends_with(".tmp")));
    let _ = std::fs::remove_dir_all(dir);
}

/// Every text the tab says is there, in Portuguese and English, for every
/// model, seat and part.
#[test]
fn every_text_of_the_tab_is_there() {
    let _on = On::new();
    let (mut s, dir) = state_in("textos", None);
    for model in 0..MODELS.len() {
        s.menu.my_pad.model = model;
        enter(&mut s, MY_PAD_TAB);
        for seat in 0..SEATS.len() {
            s.menu.my_pad.seat = seat;
            for part in s.menu.my_pad.pickable() {
                s.menu.my_pad.set_part(&part);
                for line in lines(&s) {
                    for t in [&line.label, &line.value, &line.about] {
                        assert!(!t.contains("my_pad.") && !t.contains("{0}"), "{t}");
                    }
                }
            }
            for a in s.menu.my_pad.actions() {
                assert!(!s.menu.my_pad.action_name(a).contains("my_pad."));
            }
        }
    }
    let (pt, en) = (include_str!("../../../../../../locales/pt-BR.json"), include_str!("../../../../../../locales/en.json"));
    let source = concat!(include_str!("../desenho.rs"), include_str!("../../menu.rs"));
    let mut n = 0;
    for key in source.split('"').filter(|k| k.starts_with("my_pad.") && !k.contains(['{', ' ', '\n'])) {
        let key = format!("\"{key}\":");
        assert!(pt.contains(&key) && en.contains(&key), "{key}");
        n += 1;
    }
    assert!(n > 40, "{n}");
    let _ = std::fs::remove_dir_all(dir);
}

/// Pictures of the tab, to `LARP_F10_RENDER_DIR`, with the drawings of
/// `LARP_CONTROLE_ART`: every model, at 720p, 1080p and 4K; and what was cut.
#[test]
#[ignore = "F10's pictures, drawn on the CPU; runs through the queue, in release"]
fn f10_fotos_meu_controle() {
    let Some(dir) = std::env::var_os("LARP_F10_RENDER_DIR").map(PathBuf::from) else { return };
    let kit = std::env::var_os("LARP_F10_KIT").map_or_else(|| PathBuf::from(r"X:\favela\launcher\assets\ui"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let _on = On::new();
    let (mut s, own) = state_in("fotos", None);
    enter(&mut s, MY_PAD_TAB);
    const HD: (u32, u32) = (1920, 1080);
    for tag in ["pt-BR", "en"] {
        larp_core::i18n::set_language(Some(tag));
        let shot = |s: &State, name: &str, size: (u32, u32), light: bool| {
            if !super::super::inicio::tests::wanted(name) {
                return;
            }
            let screen = screen_of(s);
            let drawn = screen.drawing.as_ref().expect("LARP_CONTROLE_ART has the drawings");
            assert!(!drawn.parts.is_empty());
            let to = dir.join(format!("meu-controle-{tag}-{name}-{}x{}.png", size.0, size.1));
            for cut in menu::retrato::fotografa(&screen, size, light, &kit, &to).into_iter().flatten() {
                println!("CORTADO\t{tag}\t{name}\t{}x{}\t{cut}", size.0, size.1);
            }
        };
        for (n, model) in MODELS.iter().enumerate() {
            s.menu.my_pad.model = n;
            settle_part(&mut s.menu.my_pad);
            for seat in 0..SEATS.len() {
                s.menu.my_pad.seat = seat;
                shot(&s, &format!("{model}-{}", SEATS[seat]), HD, false);
            }
            s.menu.my_pad.seat = FOOT;
        }
        s.menu.my_pad.model = 0;
        for size in [(1280, 720), (1280, 800), (3840, 2160)] {
            shot(&s, "dualsense", size, false);
        }
        shot(&s, "dualsense-claro", HD, true);
        s.menu.my_pad.down = Down { pad: vec!["LT", "RT", "Y"], keys: Vec::new() };
        shot(&s, "dualsense-apertados", HD, false);
        s.menu.my_pad.down = Down::default();
        choose(&mut s, "RB");
        shot(&s, "dualsense-lista", HD, false);
        let jump = text("my_pad.a.foot.a").to_owned();
        take(&mut s, &jump);
        shot(&s, "dualsense-pergunta", HD, false);
        set_list(&mut s, None);
        s.menu.note = None;
        s.menu.my_pad.model = MODELS.len() - 1;
        for size in [(1280, 720), (3840, 2160)] {
            shot(&s, "teclado", size, false);
        }
        s.menu.my_pad.model = 0;
    }
    larp_core::i18n::set_language(Some("en"));
    let _ = std::fs::remove_dir_all(own);
}

/// 23/12: the first page's own line opens it, on the button.
#[test]
fn the_first_page_opens_the_tab() {
    let _on = On::new();
    let (mut s, own) = state_in("do-inicio", None);
    enter(&mut s, super::super::HOME_TAB);
    s.menu.cursor[super::super::HOME_TAB] = super::super::inicio::HOME_PAD;
    press(&mut s, CONFIRM);
    assert_eq!((s.menu.tab, s.menu.cursor[MY_PAD_TAB]), (MY_PAD_TAB, PART_ROW));
    let _ = std::fs::remove_dir_all(own);
}

/// 23/12: the tab opens on the button's line with the presets just over it:
/// both are under the drawing on the smallest screen.
#[test]
fn the_presets_are_beside_the_button() {
    for model in [0, MODELS.len() - 1] {
        let page = Page { model, ..Page::default() };
        assert_eq!(page.rows()[PART_ROW], Row::Part);
        assert_eq!(page.rows()[PART_ROW - 1], Row::Ready);
    }
}

/// Without the drawings the tab has all its lines, and its foot says why
/// there is no drawing (what is wrong with the map comes before).
#[test]
fn without_the_drawings_the_tab_says_so() {
    if std::env::var_os("LARP_CONTROLE_ART").is_some() {
        return;
    }
    let _on = On::new();
    let (mut s, dir) = state_in("sem-desenho", None);
    enter(&mut s, MY_PAD_TAB);
    let screen = screen_of(&s);
    assert!(screen.drawing.is_none() && screen.side.is_none());
    assert_eq!(screen.lines.len(), s.menu.my_pad.rows().len());
    assert_eq!(note(&s), Some((text("my_pad.no_art").to_owned(), Tone::Later)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_switch_says_whether_the_tab_is_there() {
    const { assert!(BY_DEFAULT) };
    assert!(asked(Some("1")) && asked(Some(" 1 ")));
    assert!(!asked(Some("0")), "always a way to turn it off");
    assert_eq!((asked(None), asked(Some(""))), (BY_DEFAULT, BY_DEFAULT));
}
