//! The groups, the first page, the search and its keyboard; and pictures of
//! F10 as the player has it (`f10_fotos`).

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use super::*;

/// The search's flag and the mark's key are the program's: one test at a time.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn menu_state(name: &str, ini: &str) -> (State, PathBuf) {
    use larp_game::settings::SETTINGS;
    let path = std::env::temp_dir().join(format!("larp-f10-inicio-{name}-{}.ini", std::process::id()));
    let opts = SETTINGS
        .iter()
        .map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None })
        .collect();
    let mut menu = Menu::default();
    menu.open = true;
    let s = State { path: path.clone(), file: file::File::parse(ini), opts, menu, manager: None, live: true, applied: true, unread: false };
    (s, path)
}

fn option(s: &State, key: &str) -> usize {
    s.opts.iter().position(|o| o.def.key == key).expect("the option")
}

/// Every tab is in one group and only one, LB and RB go through them all and
/// back, and each group is opened on the tab it was left on.
#[test]
fn every_tab_is_reached_through_its_group() {
    let _alone = alone();
    let mut all: Vec<usize> = GROUPS.iter().flat_map(|g| g.1.iter().copied()).collect();
    all.sort_unstable();
    assert_eq!(all, (0..TABS.len() + ONLINE_TABS.len()).collect::<Vec<_>>());
    let (mut s, path) = menu_state("grupos", "");
    let mut seen = vec![s.menu.tab];
    loop {
        act_on_rest(&mut s, NEXT_PAGE, false);
        if s.menu.tab == seen[0] {
            break;
        }
        assert!(!seen.contains(&s.menu.tab), "round before all: {seen:?}");
        seen.push(s.menu.tab);
    }
    // (The drawn pad's tab is off here: not gone through.)
    assert_eq!(seen.len(), tab_count() - 1);
    assert!(!seen.contains(&MY_PAD_TAB));
    act_on_rest(&mut s, PREV_PAGE, false);
    assert_eq!(s.menu.tab, *seen.last().unwrap(), "back, round");
    enter(&mut s, 10);
    act_on_rest(&mut s, NEXT_GROUP, false);
    assert_ne!(group_of(s.menu.tab), group_of(10));
    act_on_rest(&mut s, PREV_GROUP, false);
    assert_eq!(s.menu.tab, 10, "the group remembers its tab");
    let _ = std::fs::remove_file(path);
}

/// The menu opens on the tab it was closed on, in the next run too, and the
/// groups of mods as they were; the search is never kept.
#[test]
fn the_menu_opens_as_it_was_left() {
    let _alone = alone();
    let _speaker = crate::modules::gameinput::haptics::live::test_alone();
    let (mut s, path) = menu_state("como-ficou", "");
    enter(&mut s, 10);
    close(&mut s);
    assert!(!searching());
    let again = Menu::from_file(&file::File::parse(&s.file.text()));
    assert_eq!(again.tab, 10);
    s.menu.open = true;
    enter(&mut s, SEARCH_TAB);
    assert!(searching());
    close(&mut s);
    assert!(!searching(), "closed: letters are the game's");
    assert_eq!(Menu::from_file(&file::File::parse(&s.file.text())).tab, 10);
    let m = Menu::from_file(&file::File::parse("[menu]\nmenu_tab = nada\nmods_groups = world, nonsense\n"));
    assert_eq!((m.tab, m.toggled.len()), (FIRST_TAB, 1));
    let _ = std::fs::remove_file(path);
}

/// The first page has what the player changed; put back to its default there
/// it stays under the cursor; A goes to its tab.
#[test]
fn the_first_page_shows_what_was_changed() {
    let _alone = alone();
    let _globals = crate::settings::test_globals();
    let queued = QUEUED.load(Relaxed);
    let (mut s, path) = menu_state("inicio", "");
    enter(&mut s, HOME_TAB);
    assert_eq!(lines_of(&s).0.len(), HOME_TOP, "nothing changed");
    let o = option(&s, "fps_counter");
    s.opts[o].wanted = Some(0);
    enter(&mut s, HOME_TAB);
    let (lines, _) = lines_of(&s);
    assert_eq!(lines.len(), HOME_TOP + 1);
    assert!(!lines[HOME_TOP].place.is_empty(), "where it is kept is said");
    // The heading is passed over, both ways.
    s.menu.cursor[HOME_TAB] = HOME_EXIT;
    act_on_rest(&mut s, DOWN, false);
    assert_eq!(s.menu.cursor[HOME_TAB], HOME_TOP);
    act_on_rest(&mut s, DEFAULT, false);
    assert_eq!(s.opts[o].wanted, None, "back to its default");
    assert_eq!(lines_of(&s).0.len(), HOME_TOP + 1, "its line stays until the page is entered again");
    act_on_rest(&mut s, RIGHT, false);
    assert_eq!(s.opts[o].wanted, Some(0), "and is changed there");
    act_on_rest(&mut s, CONFIRM, false);
    assert_eq!(s.menu.tab, tab_of("fps_counter"));
    assert_eq!(option_at(&s), Some(o), "on its own line");
    QUEUED.store(queued, Relaxed);
    let _ = std::fs::remove_file(path);
}

/// 23/12: the first page leads to the pad drawn and to the mods, and the
/// small window's key is picked there: written to the file, said on its
/// line, and taken back by the default.
#[test]
fn the_first_page_leads_to_what_is_asked_for_the_most() {
    let _alone = alone();
    let _globals = crate::settings::test_globals();
    let (mut s, path) = menu_state("inicio-caminhos", "");
    for (row, tab, at) in [(HOME_PAD, pad_tab(), None), (HOME_MODS, MODS_TAB, None), (HOME_WINDOW, CONTROL_TAB, Some(ROW_WINDOW))] {
        enter(&mut s, HOME_TAB);
        s.menu.cursor[HOME_TAB] = row;
        act_on_rest(&mut s, CONFIRM, false);
        assert_eq!(s.menu.tab, tab, "row {row}");
        assert!(at.is_none_or(|at| s.menu.cursor[tab] == at), "row {row}");
    }
    let key = crate::mods::index_of("window_key").unwrap();
    let before = crate::mods::picked(key);
    crate::mods::choose(key, 0);
    enter(&mut s, HOME_TAB);
    s.menu.cursor[HOME_TAB] = HOME_WINDOW;
    let value = |s: &State| lines_of(s).0[HOME_WINDOW].value.clone();
    assert_eq!(value(&s), larp_core::i18n::text("home.mark.no_key"), "none is said in words");
    for _ in 0..4 {
        act_on_rest(&mut s, RIGHT, false);
    }
    assert_eq!((value(&s).as_str(), s.menu.tab), ("F4", HOME_TAB));
    assert!(s.file.text().contains("mods_window_key = F4"), "{}", s.file.text());
    act_on_rest(&mut s, LEFT, false);
    assert_eq!(value(&s), "F3");
    act_on_rest(&mut s, DEFAULT, false);
    assert_eq!(crate::mods::picked(key), 0);
    // Left and right on the lines that only go somewhere change nothing and stay.
    for row in [HOME_PAD, HOME_MODS] {
        s.menu.cursor[HOME_TAB] = row;
        act_on_rest(&mut s, RIGHT, false);
        assert_eq!(s.menu.tab, HOME_TAB);
    }
    crate::mods::choose(key, before);
    tell_window();
    let _ = std::fs::remove_file(path);
}

/// A state on the first page's "Sair do jogo", nothing pressed yet.
fn on_the_exit(name: &str) -> (State, PathBuf) {
    let (mut s, path) = menu_state(name, "");
    enter(&mut s, HOME_TAB);
    s.menu.cursor[HOME_TAB] = HOME_EXIT;
    assert!(on_exit(&s));
    (s, path)
}

/// 22/12: "Sair do jogo" ends the game at the second A, never at the first,
/// and says before it what is lost.
#[test]
fn sair_do_jogo_pede_dois_toques() {
    let _alone = alone();
    let (mut s, path) = on_the_exit("sair");
    assert!(
        act_on(&mut s, CONFIRM) == Next::Stay,
        "asked once: nothing is ended"
    );
    assert!(s.menu.open && s.menu.exit_until.is_some());
    let (note, tone) = note_of(&s, false).expect("the warning");
    assert_eq!(
        (note.as_str(), tone),
        (larp_core::i18n::text("home.exit.ask"), Tone::Later)
    );
    assert!(
        act_on(&mut s, CONFIRM) == Next::Exit,
        "the second press leaves"
    );
    assert!(s.menu.exit_until.is_none());
    let _ = std::fs::remove_file(path);
}

/// Asked for once, it is forgotten after 3 s: the next A only asks again.
#[test]
fn sair_do_jogo_expira() {
    let _alone = alone();
    let (mut s, path) = on_the_exit("sair-expira");
    let t0 = Instant::now();
    s.menu.exit_until = Some(t0 + QUIT_ARMED);
    assert!(!exit_expired(
        &mut s,
        t0 + QUIT_ARMED - Duration::from_millis(1)
    ));
    assert!(exit_expired(&mut s, t0 + QUIT_ARMED));
    assert!(
        s.menu.exit_until.is_none() && note_of(&s, false).is_none(),
        "the warning goes with it"
    );
    // Late, before the poll that forgets it: asked anew too.
    s.menu.exit_until = Some(t0);
    assert!(act_on(&mut s, CONFIRM) == Next::Stay);
    assert!(s.menu.exit_until.is_some_and(|until| until > t0));
    let _ = std::fs::remove_file(path);
}

/// Any other action takes it back; B does only that, the menu stays.
#[test]
fn outra_tecla_cancela_o_sair_do_jogo() {
    let _alone = alone();
    let (mut s, path) = on_the_exit("sair-cancela");
    for other in [
        UP, DOWN, LEFT, RIGHT, BACK, DEFAULT, PIN, RESTART, NEXT_PAGE, NEXT_GROUP, SEARCH, FIRST,
    ] {
        enter(&mut s, HOME_TAB);
        s.menu.cursor[HOME_TAB] = HOME_EXIT;
        assert!(act_on(&mut s, CONFIRM) == Next::Stay, "{other:#x}");
        assert!(s.menu.exit_until.is_some(), "{other:#x}");
        assert!(act_on(&mut s, other) == Next::Stay, "{other:#x}");
        assert!(s.menu.exit_until.is_none() && s.menu.open, "{other:#x}");
        // (A restart asked for meanwhile is not what is looked at here.)
        s.menu.restart = false;
        s.menu.restart_until = None;
        s.menu.restart_confirm = false;
        enter(&mut s, HOME_TAB);
        s.menu.cursor[HOME_TAB] = HOME_EXIT;
        assert!(
            act_on(&mut s, CONFIRM) == Next::Stay,
            "{other:#x}: asked anew, not left"
        );
    }
    let _ = std::fs::remove_file(path);
}

/// With the mouse: the first click only chooses the line, the second asks,
/// the third leaves; a click on another line or tab between takes it back.
#[test]
fn sair_do_jogo_com_o_mouse() {
    let _alone = alone();
    let (mut s, path) = menu_state("sair-mouse", "");
    enter(&mut s, HOME_TAB);
    assert!(pointer_act(&mut s, Hit::Row(HOME_EXIT)));
    assert!(
        on_exit(&s) && s.menu.exit_until.is_none(),
        "chosen, nothing asked"
    );
    assert!(pointer_act(&mut s, Hit::Row(HOME_EXIT)));
    assert!(s.menu.exit_until.is_some() && !s.menu.exit_clicked, "asked");
    pointer_act(&mut s, Hit::Row(HOME_MARK));
    assert!(s.menu.exit_until.is_none(), "another line");
    pointer_act(&mut s, Hit::Row(HOME_EXIT));
    pointer_act(&mut s, Hit::Row(HOME_EXIT));
    pointer_act(&mut s, Hit::Tab(SEARCH_TAB));
    assert!(s.menu.exit_until.is_none(), "another tab");
    pointer_act(&mut s, Hit::Tab(HOME_TAB));
    pointer_act(&mut s, Hit::Row(HOME_EXIT));
    assert!(
        s.menu.exit_until.is_some() && !s.menu.exit_clicked,
        "asked anew"
    );
    pointer_act(&mut s, Hit::Row(HOME_EXIT));
    assert!(s.menu.exit_clicked, "the click that leaves");
    let _ = std::fs::remove_file(path);
}

/// In an online session the footer (the ping's place there) says the same
/// warning, over any other note; and its words are in both languages.
#[test]
fn sair_do_jogo_avisa_igual_no_online() {
    let _alone = alone();
    let (mut s, path) = on_the_exit("sair-online");
    assert!(act_on(&mut s, CONFIRM) == Next::Stay);
    let warning = note_of(&s, false);
    assert!(warning.is_some());
    assert_eq!(note_of(&s, true), warning);
    s.menu.note = Some("another".to_owned());
    assert_eq!(note_of(&s, true), warning);
    let [pt, en] = [
        include_str!("../../../../../../locales/pt-BR.json"),
        include_str!("../../../../../../locales/en.json"),
    ];
    for part in ["label", "about", "ask"] {
        let key = format!("\"home.exit.{part}\":");
        assert!(pt.contains(&key) && en.contains(&key), "{key}");
    }
    let _ = std::fs::remove_file(path);
}

/// The search finds without accents or case, by what an option does too,
/// the best named first; its options are changed in place; B goes back to
/// the field, then clears it, then closes.
#[test]
fn the_search_finds_changes_and_goes() {
    let _alone = alone();
    let _globals = crate::settings::test_globals();
    let queued = QUEUED.load(Relaxed);
    let (mut s, path) = menu_state("busca", "");
    enter(&mut s, 8);
    act_on_rest(&mut s, SEARCH, false);
    assert_eq!(s.menu.tab, SEARCH_TAB);
    assert!(text_capture(), "letters go to the search");
    typed(&mut s, "fps".chars());
    let o = option(&s, "fps_counter");
    assert!(s.menu.results.contains(&Found::Setting(o)), "{:?}", s.menu.results);
    assert!(s.menu.results.iter().all(|f| *f != Found::Tab(SEARCH_TAB)));
    let at = s.menu.results.iter().position(|f| *f == Found::Setting(o)).unwrap() + 1;
    s.menu.cursor[SEARCH_TAB] = at;
    act_on_rest(&mut s, RIGHT, false);
    assert_eq!(s.opts[o].wanted, Some(0), "changed where it was found");
    act_on_rest(&mut s, CONFIRM, false);
    assert_eq!((s.menu.tab, option_at(&s)), (tab_of("fps_counter"), Some(o)));
    act_on_rest(&mut s, SEARCH, false);
    assert_eq!(s.menu.query, "fps", "what was written is kept");
    act_on_rest(&mut s, ERASE, false);
    assert_eq!(s.menu.query, "fp");
    s.menu.cursor[SEARCH_TAB] = 1;
    act_on_rest(&mut s, BACK, false);
    assert_eq!((s.menu.cursor[SEARCH_TAB], s.menu.query.as_str()), (0, "fp"));
    act_on_rest(&mut s, BACK, false);
    assert!(s.menu.query.is_empty() && s.menu.results.is_empty() && s.menu.open);
    act_on_rest(&mut s, BACK, false);
    assert!(!s.menu.open);
    typed(&mut s, "x".repeat(100).chars());
    assert_eq!(s.menu.query.len(), MOST_QUERY);
    QUEUED.store(queued, Relaxed);
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_name_is_found_however_it_is_written() {
    let words = |t: &str| crate::mods_janela::fold(t).split_whitespace().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(rank(&words("camera"), "Câmera do carro", ""), Some(0));
    assert_eq!(rank(&words("CARRO"), "Câmera do carro", ""), Some(1));
    assert_eq!(rank(&words("arro cam"), "Câmera do carro", ""), Some(2));
    assert_eq!(rank(&words("vinheta"), "Câmera do carro", "Tira a Vinheta"), Some(3));
    assert_eq!(rank(&words("carro avião"), "Câmera do carro", ""), None);
    assert_eq!(rank(&[], "Câmera", ""), None);
}

/// The keyboard writes, changes page, erases and, done, leaves the first
/// result chosen; while it is up no other action of the menu is taken.
#[test]
fn the_keyboard_writes_a_search() {
    let _alone = alone();
    let (mut s, path) = menu_state("teclado", "");
    enter(&mut s, SEARCH_TAB);
    s.menu.keyboard = Some(Board::default());
    let key = |page: KeyPage, kind: CellKind| teclado::cells(page).iter().position(|c| c.kind == kind).expect("the key");
    for c in "FPS".chars() {
        press_key(&mut s, key(KeyPage::Abc, CellKind::Char(c)));
    }
    assert_eq!(s.menu.query, "fps");
    press_key(&mut s, key(KeyPage::Abc, CellKind::Page));
    press_key(&mut s, key(KeyPage::Accents, CellKind::Char('\u{e7}')));
    assert_eq!(s.menu.query, "fps\u{e7}");
    assert!(act_on(&mut s, RESTART) == Next::Stay, "Y is the space here, never the restart");
    assert_eq!(s.menu.query, "fps\u{e7} ");
    act_on_keyboard(&mut s, DEFAULT);
    act_on_keyboard(&mut s, DEFAULT);
    assert_eq!(s.menu.query, "fps");
    press_key(&mut s, key(KeyPage::Accents, CellKind::Done));
    assert!(s.menu.keyboard.is_none() && s.menu.cursor[SEARCH_TAB] == 1);
    // Erased to nothing, the focus leaves the key that is off now.
    s.menu.keyboard = Some(Board { at: key(KeyPage::Abc, CellKind::Erase), ..Board::default() });
    for _ in 0..3 {
        act_on_keyboard(&mut s, CONFIRM);
    }
    assert!(s.menu.query.is_empty());
    assert_eq!(s.menu.keyboard.unwrap().at, key(KeyPage::Abc, CellKind::Space));
    act_on_keyboard(&mut s, BACK);
    assert!(s.menu.keyboard.is_none() && s.menu.open, "B closes the keyboard alone");
    let _ = std::fs::remove_file(path);
}

/// The mark's key is never one that does something else of ours.
#[test]
fn the_marks_key_is_f11_and_never_f12() {
    let _alone = alone();
    set_mark_key(None);
    assert!(mark_key_down([0x41, 0x7A].into_iter()));
    assert!(!mark_key_down([0x7B].into_iter()), "F12 is the restart's and Steam's");
    set_mark_key(Some("f3"));
    assert!(mark_key_down([0x72].into_iter()) && !mark_key_down([0x7A].into_iter()));
    set_mark_key(Some("off"));
    assert!(!mark_key_down((0..=255).collect::<Vec<u8>>().into_iter()));
    for taken in ["f6", "f8", "f9", "f10", "f12"] {
        assert!(!MARK_KEYS.contains(&taken), "{taken}");
    }
    set_mark_key(None);
}

#[test]
fn the_heads_rate_says_what_is_shown_and_the_titles_own() {
    assert_eq!(live_text(31.6, 32.0), "32 fps");
    assert_eq!(live_text(31.6, 63.4), "63 (32) fps");
}

/// Every text of 20/12 is in Portuguese and English, and they differ where a
/// language would: no line of F10 is left in the code's own words.
#[test]
fn every_line_of_the_experiments_has_its_words() {
    let [pt, en] = [include_str!("../../../../../../locales/pt-BR.json"), include_str!("../../../../../../locales/en.json")];
    for def in larp_game::settings::SETTINGS.iter().filter(|d| d.key.starts_with("exp_")) {
        for part in ["label", "about"] {
            let key = format!("\"setting.{}.{part}\":", def.key);
            assert!(pt.contains(&key) && en.contains(&key), "{key}");
        }
    }
    // (Why it waits for the restart is said under each of them, in the menu's language.)
    let why = "\"setting.start_reason.experiment\":";
    assert!(pt.contains(why) && en.contains(why));
    for (name, _) in GROUPS {
        assert!(pt.contains(&format!("\"{name}\":")) && en.contains(&format!("\"{name}\":")), "{name}");
    }
}

/// FAVELA (20/12, the owner's order): pictures of the steps under the values,
/// to `LARP_F10_RENDER_DIR`: one option at each of its values, "default" with
/// the game's own known and not, a long scale and a list that is none, at
/// 720p, 1080p and 4K, over a light scene, with the menu at its least opaque
/// and in the languages with the longest words.
#[test]
#[ignore = "F10's pictures, drawn on the CPU; runs through the queue, in release"]
fn f10_fotos_grau() {
    let _alone = alone();
    let Some(dir) = std::env::var_os("LARP_F10_RENDER_DIR").map(PathBuf::from) else { return };
    let kit = std::env::var_os("LARP_F10_KIT").map_or_else(|| PathBuf::from(r"X:\favela\launcher\assets\ui"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut s, path) = menu_state("grau", "");
    let shot = |s: &State, name: &str, size: (u32, u32), light: bool| {
        menu::retrato::fotografa(&screen_of(s), size, light, &kit, &dir.join(format!("grau-{name}-{}x{}.png", size.0, size.1)));
    };
    const HD: (u32, u32) = (1920, 1080);
    let tab = |name: &str| TABS.iter().position(|t| t.0 == name).unwrap();
    larp_core::i18n::set_language(Some("pt-BR"));
    for (i, opt) in s.opts.iter_mut().enumerate() {
        opt.title = (i % 3 != 0).then(|| opt.def.choices[opt.def.choices.len() / 2].value);
    }
    let light_tab = tab("menu.tab.light");
    enter(&mut s, light_tab);
    // (By its key: the sections put the lines in another order than the table's.)
    let o = option(&s, "directional_shadow_quality");
    s.menu.cursor[light_tab] = (0..200).find(|&at| { s.menu.cursor[light_tab] = at; option_at(&s) == Some(o) }).unwrap();
    for size in [(1280, 720), HD, (3840, 2160)] {
        s.opts[o].wanted = Some(1);
        shot(&s, "sombra-antes", size, false);
        s.opts[o].wanted = Some(3);
        shot(&s, "sombra-depois", size, false);
    }
    for (name, cursor) in [("menu.tab.image", 2), ("menu.tab.nvidia", 1), ("menu.tab.screen", 1), ("menu.tab.geometry", 1), ("menu.tab.mods", 0), ("menu.tab.controle", 2)] {
        let t = tab(name);
        enter(&mut s, t);
        s.menu.cursor[t] = cursor;
        for (n, &o) in on_tab(&s, t).iter().enumerate().filter(|(n, _)| n % 2 == 0) {
            s.opts[o].wanted = Some(n % s.opts[o].def.choices.len());
        }
        shot(&s, name.trim_start_matches("menu.tab."), HD, false);
    }
    enter(&mut s, light_tab);
    shot(&s, "claro", HD, true);
    let k = own_index(MENU_OPACITY_KEY).unwrap();
    s.menu.set_own(k, Some("40".to_owned()));
    shot(&s, "claro-vidro-40", HD, true);
    s.menu.set_own(k, None);
    for tag in ["de", "pl", "fr"] {
        larp_core::i18n::set_language(Some(tag));
        shot(&s, &format!("sombra-{tag}"), (1280, 720), false);
    }
    larp_core::i18n::set_language(Some("en"));
    let _ = std::fs::remove_file(path);
}

/// `LARP_F10_SO=inicio,letras`: only the pictures whose name begins so.
pub(in super::super) fn wanted(name: &str) -> bool {
    let only = std::env::var("LARP_F10_SO").unwrap_or_default();
    only.is_empty() || only.split(',').any(|o| name.starts_with(o))
}

/// 23/12: pictures of the column beside the list, to `LARP_F10_RENDER_DIR`,
/// with the comparison pictures of `LARP_AJUDAS_ART`: options at more than
/// one of their values, one with none known, one with no picture, an open
/// list and the preset, at 720p, 800p, 1080p and 4K and with large letters.
#[test]
#[ignore = "F10's pictures, drawn on the CPU; runs through the queue, in release"]
fn f10_comparacao() {
    let _alone = alone();
    let Some(dir) = std::env::var_os("LARP_F10_RENDER_DIR").map(PathBuf::from) else { return };
    let kit = std::env::var_os("LARP_F10_KIT").map_or_else(|| PathBuf::from(r"X:\favela\launcher\assets\ui"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut s, path) = menu_state("comparacao", "");
    s.menu.live = "63 (32) fps".to_owned();
    const HD: (u32, u32) = (1920, 1080);
    // (Option, value, and whether a picture is there: at its own level, or as an example.)
    const SHOWN: &[(&str, Option<&str>, Option<bool>)] = &[
        ("directional_shadow_quality", Some("low"), Some(true)),
        ("directional_shadow_quality", Some("ultra"), Some(true)),
        ("reflection_quality", None, Some(false)),
        ("upscaler_mode", Some("quality"), Some(true)),
        ("frame_generation", Some("2x"), Some(true)),
        ("host_rt", Some("on"), Some(true)),
        ("host_rt", Some("off"), Some(true)),
        ("heat_haze", Some("on"), Some(true)),
        ("first_person", Some("on"), Some(true)),
        ("global_illumination_quality", Some("high"), Some(true)),
        ("crowd_density", Some("150%"), Some(true)),
        ("water_quality", Some("medium"), Some(true)),
        ("draw_scale", Some("20%"), Some(true)),
        ("resolution", Some("3840x2160"), Some(true)),
        ("overlay_opacity", None, None),
    ];
    for tag in ["pt-BR", "en"] {
        larp_core::i18n::set_language(Some(tag));
        let shot = |s: &State, name: &str, size: (u32, u32), light: bool| {
            if !wanted(name) {
                return;
            }
            let to = dir.join(format!("comparacao-{tag}-{name}-{}x{}.png", size.0, size.1));
            for c in menu::retrato::fotografa(&screen_of(s), size, light, &kit, &to).into_iter().flatten() {
                println!("CORTADO\t{tag}\t{name}\t{}x{}\t{c}", size.0, size.1);
            }
        };
        enter(&mut s, HOME_TAB);
        s.menu.cursor[HOME_TAB] = 0;
        for size in [(1280, 720), (1280, 800), HD, (3840, 2160)] {
            shot(&s, "inicio", size, false);
        }
        s.menu.cursor[HOME_TAB] = HOME_WINDOW;
        shot(&s, "inicio-janelinha", HD, false);
        for &(key, value, picture) in SHOWN {
            let o = option(&s, key);
            s.opts[o].wanted = value.map(|v| s.opts[o].def.choices.iter().position(|c| c.text == v).unwrap());
            let t = tab_of(key);
            enter(&mut s, t);
            s.menu.cursor[t] = (0..200).find(|&at| { s.menu.cursor[t] = at; option_at(&s) == Some(o) }).unwrap();
            let side = screen_of(&s).side.expect("the column");
            if std::env::var_os("LARP_AJUDAS_ART").is_some() {
                assert_eq!(side.photo.as_ref().map(|p| p.known), picture, "{key}");
            }
            shot(&s, &format!("{key}-{}", value.unwrap_or("padrao")), HD, false);
            if key == "directional_shadow_quality" && value == Some("ultra") {
                for size in [(1280, 720), (1280, 800), (3840, 2160)] {
                    shot(&s, key, size, false);
                }
                shot(&s, "sobre-claro", HD, true);
                let k = own_index(MENU_SCALE_KEY).unwrap();
                s.menu.set_own(k, Some("150".to_owned()));
                shot(&s, "letras-150", HD, false);
                s.menu.set_own(k, None);
            }
            if key == "upscaler_mode" {
                act_on_rest(&mut s, CONFIRM, false);
                shot(&s, "lista-aberta", HD, false);
                set_list(&mut s, None);
            }
        }
    }
    larp_core::i18n::set_language(Some("en"));
    let _ = std::fs::remove_file(path);
}

/// Pictures of F10 with its own options and words, at 720p, 1080p and 4K, in
/// Portuguese and English, to `LARP_F10_RENDER_DIR`; and the pieces of text
/// that did not fit, said (a name of a tab or of a group cut is a failure).
#[test]
#[ignore = "F10's pictures, drawn on the CPU; runs through the queue, in release"]
fn f10_fotos() {
    let _alone = alone();
    let Some(dir) = std::env::var_os("LARP_F10_RENDER_DIR").map(PathBuf::from) else { return };
    let kit = std::env::var_os("LARP_F10_KIT").map_or_else(|| PathBuf::from(r"X:\favela\launcher\assets\ui"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let (mut s, path) = menu_state("fotos", "");
    // (`LARP_F10_SECOES=0`: the same pictures with the plain lists of before.)
    s.menu.sections = secoes::asked();
    for key in ["fps_counter", "upscaler", "upscaler_mode", "texture_detail", "motion_blur"] {
        let o = option(&s, key);
        s.opts[o].wanted = Some(0);
    }
    s.menu.live = "63 (32) fps".to_owned();
    let mut cut_names = Vec::new();
    for tag in ["pt-BR", "en"] {
        larp_core::i18n::set_language(Some(tag));
        let mut shot = |s: &State, name: &str, size: (u32, u32), light: bool| {
            if !wanted(name) {
                return;
            }
            let to = dir.join(format!("{tag}-{name}-{}x{}.png", size.0, size.1));
            let screen = screen_of(s);
            let names: Vec<String> = screen.tabs.iter().map(|t| t.name.clone()).chain(screen.groups.iter().map(|g| g.name.clone())).collect();
            let Some(cut) = menu::retrato::fotografa(&screen, size, light, &kit, &to) else { return };
            for c in cut {
                println!("CORTADO\t{tag}\t{name}\t{}x{}\t{c}", size.0, size.1);
                if names.iter().any(|n| *n == c.trim_end_matches('\u{2026}')) {
                    cut_names.push(format!("{tag} {name} {}x{} {c}", size.0, size.1));
                }
            }
        };
        const HD: (u32, u32) = (1920, 1080);
        enter(&mut s, HOME_TAB);
        s.menu.cursor[HOME_TAB] = 1;
        for size in [(1280, 720), HD, (3840, 2160)] {
            shot(&s, "inicio", size, false);
        }
        shot(&s, "inicio-claro", HD, true);
        enter(&mut s, SEARCH_TAB);
        s.menu.query.clear();
        typed(&mut s, if tag == "en" { "shadow" } else { "sombra" }.chars());
        s.menu.cursor[SEARCH_TAB] = 1;
        shot(&s, "busca", HD, false);
        s.menu.cursor[SEARCH_TAB] = 0;
        s.menu.keyboard = Some(Board { at: 9, ..Board::default() });
        for size in [(1280, 720), HD] {
            shot(&s, "busca-teclado", size, false);
        }
        s.menu.keyboard = Some(Board { page: KeyPage::Accents, ..Board::default() });
        shot(&s, "busca-acentos", HD, false);
        s.menu.keyboard = None;
        for (tab, name) in TABS.iter().enumerate().filter(|(t, _)| *t != HOME_TAB && *t != SEARCH_TAB) {
            enter(&mut s, tab);
            s.menu.cursor[tab] = 0;
            let name = name.0.trim_start_matches("menu.tab.");
            shot(&s, &format!("aba-{name}"), HD, false);
            // (An options' tab too long for the screen: its end too.)
            if tab == MECHANICS_TAB || tab >= FIRST_SETTINGS_TAB && tab < HOME_TAB {
                act_on_rest(&mut s, LAST, false);
                shot(&s, &format!("aba-{name}-fim"), HD, false);
            }
        }
        // The largest letters (`menu_scale = 150`), where the names are the longest.
        let k = own_index(MENU_SCALE_KEY).unwrap();
        s.menu.set_own(k, Some("150".to_owned()));
        for name in ["menu.tab.nvidia", "menu.tab.textures", "menu.tab.light", "menu.tab.screen", "menu.tab.controle"] {
            let t = TABS.iter().position(|t| t.0 == name).unwrap();
            enter(&mut s, t);
            s.menu.cursor[t] = 1;
            for size in [HD, (3840, 2160)] {
                shot(&s, &format!("letras-150-{}", name.trim_start_matches("menu.tab.")), size, false);
            }
        }
        s.menu.set_own(k, None);
    }
    larp_core::i18n::set_language(Some("en"));
    let _ = std::fs::remove_file(path);
    assert!(cut_names.is_empty(), "names of tabs or groups cut: {cut_names:?}");
}
