//! The options' tabs in sections.

use std::path::PathBuf;

use super::*;
use larp_game::settings::SETTINGS;

/// A state with `ini` as its file, the switch on, on tab `tab`.
fn state(name: &str, ini: &str, tab: usize) -> (State, PathBuf) {
    let path = std::env::temp_dir().join(format!("larp-f10-secoes-{name}-{}.ini", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let file = file::File::parse(ini);
    let mut opts: Vec<super::super::super::Opt> =
        SETTINGS.iter().map(|def| super::super::super::Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect();
    for e in file.entries() {
        if let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key)
            && let Some(pick) = super::super::super::parse(o.def, e.value)
        {
            (o.wanted, o.running) = (pick, pick);
        }
    }
    let menu = Menu { sections: true, open: true, tab, ..Menu::default() };
    (State { path: path.clone(), file, opts, menu, manager: None, live: false, applied: true, unread: false }, path)
}

fn option(s: &State, key: &str) -> usize {
    s.opts.iter().position(|o| o.def.key == key).expect("the option")
}

fn tab(name: &str) -> usize {
    TABS.iter().position(|t| t.0 == name).expect("the tab")
}

/// The cursor on option `key`, on its tab.
fn aim(s: &mut State, key: &str) -> usize {
    let o = option(s, key);
    let t = tab_of(key);
    s.menu.tab = t;
    s.menu.cursor[t] = rows(s, t).iter().position(|r| *r == TabRow::Setting(o)).expect("on its tab");
    o
}

fn act(s: &mut State, act: u32) {
    s.menu.note = None;
    act_on_rest(s, act, false);
}

fn option_tabs() -> impl Iterator<Item = usize> {
    (0..TABS.len()).filter(|&t| t == MECHANICS_TAB || (FIRST_SETTINGS_TAB..HOME_TAB).contains(&t))
}

/// Every option is in one section, on the tab it is on, or is one nothing
/// reads; no section names an option there is not; the headings' texts are
/// in the two languages.
#[test]
fn every_option_is_in_one_section_of_its_own_tab() {
    for def in SETTINGS {
        let n = SECTIONS.iter().flat_map(|s| s.keys).filter(|k| **k == def.key).count();
        assert_eq!(n, usize::from(!NO_READER.contains(&def.key)), "{} in {n} sections", def.key);
    }
    for s in SECTIONS {
        let t = tab(s.tab);
        for key in s.keys {
            assert!(SETTINGS.iter().any(|d| d.key == *key), "{key} is no option");
            assert_eq!(tab_of(key), t, "{key} under {}", s.title);
        }
    }
    // (The table itself says it of the four: no reader was found.)
    for key in NO_READER {
        assert!(SETTINGS.iter().any(|d| d.key == key && d.about.contains("no reader of it was found")), "{key}");
    }
    assert_eq!(SETTINGS.iter().filter(|d| d.about.contains("no reader of it was found")).count(), NO_READER.len());
}

/// Every key of these texts is in Portuguese and English, with the same
/// numbers in both.
#[test]
fn every_text_of_the_sections_is_in_the_two_languages() {
    let [pt, en] = [include_str!("../../../../../../locales/pt-BR.json"), include_str!("../../../../../../locales/en.json")];
    let of = |file: &str, key: &str| -> String {
        let at = file.find(&format!("\"{key}\":")).unwrap_or_else(|| panic!("{key} has no text"));
        file[at..].lines().next().unwrap().split_once("\": \"").expect("a text").1.to_owned()
    };
    let code = include_str!("../secoes.rs");
    let keys: std::collections::BTreeSet<&str> =
        code.split('"').filter(|t| ["menu.section.", "menu.idle.", "menu.reset.", "menu.tag."].iter().any(|p| t.starts_with(p))).collect();
    assert!(keys.len() > 50, "{}", keys.len());
    for key in keys {
        let (a, b) = (of(pt, key), of(en, key));
        for n in ["{0}", "{1}", "{default}", "{confirm}"] {
            assert_eq!(a.contains(n), b.contains(n), "{key}: {n}");
        }
    }
    // DLSS 5's reason for waiting for a start is one of the locales too.
    let dlss5 = SETTINGS.iter().find(|d| d.key == "dlss5").unwrap();
    assert!(file::when_localized(dlss5.when).contains(text("setting.start_reason.dlss5")));
}

/// On from the factory; only a word for "off" brings the plain lists back, and
/// the menu made from a file with nothing said has them.
#[test]
fn the_sections_are_on_unless_said_off() {
    for said in [None, Some(""), Some("1"), Some("on"), Some("true"), Some("anything")] {
        assert!(asked_of(said), "{said:?}");
    }
    for said in ["0", "off", " OFF ", "false", "no"] {
        assert!(!asked_of(Some(said)), "{said:?}");
    }
    if std::env::var_os("LARP_F10_SECOES").is_none() {
        let _held = crate::settings::test_globals();
        assert!(Menu::from_file(&file::File::parse("")).sections);
    }
}

/// Off, the tabs are as they were: the preset's rows and the options alone.
#[test]
fn with_the_switch_off_the_tabs_are_the_plain_lists() {
    let (mut s, _) = state("desligada", "[untested]\ntexture_quality = high\n", 0);
    s.menu.sections = false;
    for t in option_tabs() {
        s.menu.tab = t;
        // (The four nothing reads are left out here too; the file has one of them.)
        let options: Vec<usize> = (0..s.opts.len())
            .filter(|&o| tab_of(s.opts[o].def.key) == t && (!NO_READER.contains(&s.opts[o].def.key) || s.opts[o].def.key == "texture_quality"))
            .collect();
        let rows = rows(&s, t);
        assert_eq!(rows.len(), options.len() + preset_rows(t), "{}", TABS[t].0);
        assert!(!rows.iter().any(|r| matches!(r, TabRow::Heading(_) | TabRow::Reset)));
        let (lines, _) = lines_of(&s);
        assert!(lines.iter().all(|l| !l.dim && !l.header && l.place.is_empty()));
    }
}

/// On, every tab begins with a heading (Imagem with the preset), ends with
/// the way back, and the cursor goes round every line but the headings.
#[test]
fn the_cursor_goes_over_the_headings() {
    let _held = crate::settings::test_globals();
    let (mut s, _) = state("cursor", "", 0);
    for t in option_tabs() {
        s.menu.tab = t;
        let all = rows(&s, t);
        assert!(matches!(all[preset_rows(t)], TabRow::Heading(_)));
        assert_eq!(all.last(), Some(&TabRow::Reset));
        assert!(all.windows(2).all(|w| !matches!(w, [TabRow::Heading(_), TabRow::Heading(_) | TabRow::Reset])), "an empty section");
        let choosable = all.iter().filter(|r| !matches!(r, TabRow::Heading(_))).count();
        for dir in [DOWN, UP] {
            let start = lines_of(&s).1;
            let mut seen = std::collections::BTreeSet::new();
            loop {
                let (lines, at) = lines_of(&s);
                assert!(!lines[at].header && lines.len() == all.len());
                assert!(seen.insert(at), "round before all of {}", TABS[t].0);
                act(&mut s, dir);
                if lines_of(&s).1 == start {
                    break;
                }
            }
            assert_eq!(seen.len(), choosable, "{}", TABS[t].0);
        }
        act(&mut s, FIRST);
        assert_eq!(s.menu.cursor[t], usize::from(preset_rows(t) == 0));
        act(&mut s, LAST);
        assert_eq!(s.menu.cursor[t], all.len() - 1);
    }
}

/// An option nothing reads is on no tab and in no search, until the file has
/// a value of it; its line then says so, and the file keeps it as it was.
#[test]
fn an_option_with_no_reader_shows_only_where_the_file_has_it() {
    let (s, _) = state("sem-leitor", "", 0);
    for key in NO_READER {
        let o = option(&s, key);
        assert!(!on_tab(&s, tab_of(key)).contains(&o) && left_out(&s, o), "{key}");
    }
    let (mut s, _) = state("sem-leitor-2", "[untested]\ntexture_quality = high\n", 0);
    let o = aim(&mut s, "texture_quality");
    assert!(!left_out(&s, o));
    // (No settings manager is hooked here: the reason that holds with one too is said, not "no hooks".)
    assert!(s.manager.is_none());
    for live in [false, true] {
        s.live = live;
        let (lines, at) = lines_of(&s);
        assert!(lines[at].dim && lines[at].status == text("menu.idle.no_reader"), "{:?}", lines[at]);
        assert_eq!(lines[at - 1].label, format("menu.section.changed", &[&text("menu.section.no_reader"), &1]));
    }
    // An option something reads says what is missing: the hooks.
    let other = option(&s, "water_quality");
    assert_eq!(line(&s, other, None).status, text("menu.status.no_hooks"));
    assert!(s.file.text().contains("texture_quality = high"), "the file's line stays");
}

/// What a line that does nothing says, by the others' choices.
#[test]
fn a_line_that_does_nothing_is_quiet_and_says_why() {
    let why = |ini: &str, key: &str| {
        let (s, _) = state("motivo", ini, 0);
        idle(&s, option(&s, key))
    };
    for (ini, key, want) in [
        ("", "hdr_max_nits", Some("menu.idle.hdr")),
        ("[picture]\nhdr = on\n", "hdr_max_nits", None),
        ("", "reflex_sleep_limit", None),
        ("[picture]\nreflex = off\n", "reflex_sleep_limit", Some("menu.idle.reflex")),
        ("[picture]\nupscaler = off\n", "upscaler_sharpening", Some("menu.idle.upscaler")),
        ("[picture]\nupscaler = off\n", "scaling_mode", None),
        ("", "scaling_mode", Some("menu.idle.not_upscaled")),
        ("[picture]\nupscaler = fsr\n", "dlss5", Some("menu.idle.dlss")),
        ("", "dlss5", None),
        ("", "frame_generation_target", Some("menu.idle.dynamic")),
        ("[picture]\nframe_generation = dynamic\n", "frame_generation_target", None),
        ("[picture]\nframe_generation = 2x\n", "frame_warp", Some("menu.idle.no_frame_generation")),
        ("[picture]\nmotion_blur = off\n", "motion_blur_scale", Some("menu.idle.motion_blur")),
        ("", "motion_blur_scale", None),
        ("", "rt_directional_shadows", Some("menu.idle.rays")),
        ("[picture]\nhost_rt = on\n", "rt_directional_shadows", None),
        ("[picture]\nhost_rt = on\n", "rt_local_shadows", Some("menu.idle.held_low")),
        ("", "overlay_graph", Some("menu.idle.counter_full")),
        ("[picture]\nfps_counter = full\n", "overlay_graph", None),
        ("", "exp_sharpener_cas", Some("menu.idle.sharpness")),
        ("[picture]\nupscaler = fsr\n", "exp_sharpener_cas", Some("menu.idle.fsr_sharpens")),
        ("[picture]\nupscaler_sharpening = 0.3\n", "exp_sharpener_cas", None),
        ("[picture]\nframe_generation = 2x\n", "exp_frame_pacing", Some("menu.idle.no_frame_generation")),
        ("[picture]\nframe_generation = off\n", "exp_frame_pacing", None),
        ("[picture]\nupscaler = off\n", "exp_secondary_mip_bias", Some("menu.idle.upscaler")),
        ("", "exp_secondary_mip_bias", None),
        ("[picture]\nupscaler = off\n", "exp_aniso_16", None),
        ("", "exp_full_reflections", Some("menu.idle.rays")),
        ("", "hud_placement", Some("menu.idle.wide_only")),
        ("[picture]\nresolution = 3440x1440\n", "hud_placement", None),
        ("[picture]\nhost_rt = on\n", "exp_full_reflections", None),
        ("", "global_illumination_quality", None),
        ("[picture]\nglobal_illumination_quality = ultra\n", "global_illumination_quality", None),
        ("[picture]\nglobal_illumination_quality = low\n", "global_illumination_quality", None),
        ("[picture]\nglobal_illumination_quality = medium\n", "global_illumination_quality", None),
        ("[picture]\ntaa = 1\n", "taa", None),
        ("[picture]\nreflex = off\nframe_generation = 2x\n", "reflex_sleep_limit", None),
        ("", "xell", Some("menu.idle.xess_frames")),
        ("", "frame_generation_backend", Some("menu.idle.frame_generation")),
        ("[picture]\nframe_generation_backend = xess\n", "frame_generation_backend", None),
        ("[picture]\nframe_generator = xess\n", "xell", None),
        ("[picture]\nframe_generator = xess\n", "reflex", Some("menu.idle.xess_latency")),
    ] {
        assert_eq!(why(ini, key), want, "{key} with {ini:?}");
    }
    // Quiet, but the player still chooses: only the environment's lines are not theirs.
    let _held = crate::settings::test_globals();
    let (mut s, path) = state("motivo-muda", "", 0);
    let o = aim(&mut s, "hdr_max_nits");
    let (lines, at) = lines_of(&s);
    assert!(lines[at].dim && !lines[at].status.is_empty() && lines[at].steps);
    act(&mut s, RIGHT);
    assert_eq!(s.opts[o].wanted, Some(0));
    assert_eq!(line(&s, o, None).place, text("menu.tag.waits"), "the change waits for the game to be opened again");
    let _ = std::fs::remove_file(path);
}

/// On a card with no DLSS the default upscaler is FSR, or none: the lines of
/// DLSS alone are quiet, whatever the menu's word is.
#[test]
fn the_default_upscaler_is_the_one_that_answers() {
    use larp_gpu::dlss::{DLSS, FSR, OWN};
    let (mut s, _) = state("sem-dlss", "[picture]\nupscaler_sharpening = 0.3\n", 0);
    let why = |s: &State, key: &str, answers| idle_with(s, option(s, key), Run { upscaler: Some(answers), ..Run::default() });
    for key in ["dlss5", "ray_reconstruction", "exp_dlss_recovery"] {
        assert_eq!(why(&s, key, FSR), Some("menu.idle.dlss"), "{key}");
        assert_eq!(why(&s, key, OWN), Some("menu.idle.dlss"), "{key}");
        assert_eq!(why(&s, key, DLSS), None, "{key}");
    }
    assert_eq!(why(&s, "exp_sharpener_cas", FSR), Some("menu.idle.fsr_sharpens"));
    assert_eq!(why(&s, "upscaler_sharpening", OWN), Some("menu.idle.upscaler"));
    assert_eq!(why(&s, "scaling_mode", OWN), None);
    // DLSS chosen and not there: the same.
    let o = option(&s, "upscaler");
    s.opts[o].wanted = s.opts[o].def.choices.iter().position(|c| c.text == "dlss");
    assert_eq!(why(&s, "dlss5", OWN), Some("menu.idle.dlss"));
}

/// What the engine says of the run goes before the words: XeSS's swap chain
/// that is not there yet leaves Reflex and Anti-Lag, and HDR is on where the
/// launcher's variable has it.
#[test]
fn the_run_goes_before_the_menu_s_words() {
    let why = |s: &State, key: &str, run| idle_with(s, option(s, key), run);
    let (s, _) = state("xess-espera", "[picture]\nframe_generation_backend = xess\nframe_generation = 2x\nanti_lag = on\n", 0);
    for key in ["reflex", "reflex_sleep_limit", "anti_lag", "anti_lag_max_fps"] {
        assert_eq!(why(&s, key, Run { xess: Some(false), ..Run::default() }), None, "{key}: it waits for a start");
        assert_eq!(why(&s, key, Run { xess: Some(true), ..Run::default() }), Some("menu.idle.xess_latency"), "{key}");
    }
    assert_eq!(why(&s, "xell", Run { xess: Some(false), ..Run::default() }), None, "asked for");
    let (s, _) = state("hdr-lancador", "", 0);
    for key in ["hdr_max_nits", "hdr_paper_white"] {
        assert_eq!(why(&s, key, Run { hdr: Some(true), ..Run::default() }), None, "{key}");
        assert_eq!(why(&s, key, Run { hdr: Some(false), ..Run::default() }), Some("menu.idle.hdr"), "{key}");
    }
}

/// A variable's number, or another name it takes, is read as the choice it is.
#[test]
fn a_variable_s_number_is_the_choice_it_is() {
    let (mut s, _) = state("variavel", "", 0);
    for (key, said, value, want) in [
        ("frame_generation", "0", 0.0, "off"),
        ("frame_generation", "dyn", f64::from(larp_gpu::dlssfg::DYNAMIC), "dynamic"),
        ("host_rt", "0", 0.0, "off"),
        ("host_rt", "rt-cores", 1.0, "on"),
        ("upscaler", "2", 2.0, "fsr"),
    ] {
        let o = option(&s, key);
        s.opts[o].env = Some((said.to_owned(), value));
        assert_eq!(word(&s, key).as_deref(), Some(want), "{key} = {said}");
        s.opts[o].env = None;
    }
}

/// A line nothing reads stays under the cursor when it is put back, until the
/// menu closes: the next press is not another option's.
#[test]
fn a_line_with_no_reader_stays_until_the_menu_closes() {
    let _held = crate::settings::test_globals();
    for sections in [true, false] {
        let (mut s, path) = state("sem-leitor-fica", "[untested]\ndesired_fps = 60\ngraphics_quality_preset = 2\n", 0);
        s.menu.sections = sections;
        let o = aim(&mut s, "desired_fps");
        let other = option(&s, "graphics_quality_preset");
        assert!(s.opts[o].wanted.is_some() && s.opts[other].wanted.is_some(), "the file's two");
        act(&mut s, DEFAULT);
        assert!(s.opts[o].wanted.is_none() && !left_out(&s, o));
        assert_eq!(row_at(&s), Some(TabRow::Setting(o)), "the cursor is still on it");
        act(&mut s, RIGHT);
        assert!(s.opts[o].wanted.is_some() && s.opts[other].wanted.is_some(), "the press is its own");
        act(&mut s, DEFAULT);
        close_with(&mut s, 0);
        assert!(left_out(&s, o) && !left_out(&s, other), "gone once closed");
        let _ = std::fs::remove_file(path);
    }
}

/// The factory's values are the owner's: Reflex's limit off, HDR off, DLSS 5
/// off, no experiment on.
#[test]
fn the_factory_values_are_as_decided() {
    let of = |key: &str| SETTINGS.iter().find(|d| d.key == key).unwrap().target.layer_default();
    for key in ["reflex_sleep_limit", "dlss5", "frame_generation", "frame_warp", "hdr", "fps_counter", "ray_reconstruction", "host_rt"] {
        assert_eq!(of(key), Some("off"), "{key}");
    }
    assert!(SETTINGS.iter().filter(|d| d.key.starts_with("exp_")).all(|d| d.target.layer_default() == Some("off")));
}

/// X puts the line back; again, its section (asked first); again, undone.
/// Each in one writing, and nothing outside the section changes.
#[test]
fn a_section_goes_back_to_default_and_returns() {
    let _held = crate::settings::test_globals();
    let ini = "[picture]\nfps_counter = full\noverlay_position = top_right\noverlay_size = 130%\nlanguage = de\nhdr = on\n";
    let (mut s, path) = state("secao", ini, 0);
    s.menu.language_start = None;
    let wanted = |s: &State, key: &str| s.opts[option(s, key)].wanted.is_some();
    let before = s.file.text();
    aim(&mut s, "fps_counter");
    act(&mut s, DEFAULT);
    assert!(!wanted(&s, "fps_counter") && wanted(&s, "overlay_position"), "the line alone");
    assert!(matches!(s.menu.back, Back::Armed { .. }) && s.menu.note.is_some(), "the section is asked for");
    act(&mut s, DEFAULT);
    assert!(!wanted(&s, "overlay_position") && !wanted(&s, "overlay_size"));
    assert!(wanted(&s, "language") && wanted(&s, "hdr"), "other sections stay");
    assert!(std::fs::read_to_string(&path).unwrap().contains("overlay_position = default"), "written");
    act(&mut s, DEFAULT);
    assert!(wanted(&s, "overlay_position") && wanted(&s, "overlay_size"), "undone");
    assert!(wanted(&s, "fps_counter"), "the first line too");
    assert_eq!(s.menu.back, Back::Idle);
    // Asked, and the cursor goes away and comes back: it asks anew.
    let (mut s3, path3) = state("secao-volta", ini, 0);
    aim(&mut s3, "fps_counter");
    for a in [DEFAULT, DOWN, UP, DEFAULT] {
        act(&mut s3, a);
    }
    assert!(wanted(&s3, "overlay_size") && matches!(s3.menu.back, Back::Armed { .. }));
    let _ = std::fs::remove_file(path3);
    // From one line to the next, X each time: only the lines, never the section.
    let (mut s2, path2) = state("secao-linhas", ini, 0);
    aim(&mut s2, "fps_counter");
    act(&mut s2, DEFAULT);
    act(&mut s2, DOWN);
    act(&mut s2, DEFAULT);
    assert!(wanted(&s2, "overlay_size"), "the next line's X is that line's");
    // Too late, it asks again.
    let o = aim(&mut s, "overlay_position");
    let what = What::Section { tab: s.menu.tab, of: place_of("overlay_position").0 };
    let now = Instant::now();
    press(&mut s, what, Some(o), now);
    press(&mut s, what, Some(o), now + ALL_OFF_ARMED);
    assert!(wanted(&s, "overlay_position") && matches!(s.menu.back, Back::Armed { .. }));
    let keys = |t: &str| file::File::parse(t).entries().filter(|e| !e.key.is_empty()).map(|e| e.key.to_owned()).collect::<std::collections::BTreeSet<_>>();
    assert!(keys(&before).is_subset(&keys(&s.file.text())), "no line of the player's file is lost");
    let _ = (std::fs::remove_file(path), std::fs::remove_file(path2));
}

/// The tab's last line: A asks, A does, A undoes; the language stays.
#[test]
fn a_tab_goes_back_to_default_but_for_the_language() {
    let _held = crate::settings::test_globals();
    let screen = tab("menu.tab.screen");
    let (mut s, path) = state("aba", "[picture]\nfps_counter = full\nlanguage = de\nhdr = on\nupscaler = fsr\n", screen);
    act(&mut s, LAST);
    let count = |s: &State| s.opts.iter().filter(|o| o.wanted.is_some()).count();
    assert_eq!(count(&s), 4);
    let (lines, at) = lines_of(&s);
    assert_eq!(lines[at].value, format("menu.reset.count", &[&2]));
    act(&mut s, CONFIRM);
    assert_eq!(count(&s), 4, "asked only");
    act(&mut s, CONFIRM);
    assert!(s.opts[option(&s, "language")].wanted.is_some() && s.opts[option(&s, "upscaler")].wanted.is_some());
    assert_eq!(count(&s), 2);
    act(&mut s, CONFIRM);
    assert_eq!(count(&s), 4, "undone");
    // Chosen anew before the way back: that one stays as chosen.
    act(&mut s, CONFIRM);
    act(&mut s, CONFIRM);
    let o = option(&s, "fps_counter");
    let new = s.opts[o].def.choices.iter().position(|c| c.text == "simple");
    change(&mut s, o, new);
    act(&mut s, CONFIRM);
    assert_eq!(s.opts[o].wanted, new, "the newer choice is kept");
    assert!(s.opts[option(&s, "hdr")].wanted.is_some(), "the others are back");
    let _ = std::fs::remove_file(path);
}

/// The rays' line stops on Desligado and RT Cores; "emulado" only where the
/// file still has it.
#[test]
fn the_rays_line_has_no_emulated_step() {
    let _held = crate::settings::test_globals();
    let words = |ini: &str, sections: bool| {
        let (mut s, path) = state("raios", ini, 0);
        s.menu.sections = sections;
        let o = aim(&mut s, "host_rt");
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..8 {
            seen.insert(s.opts[o].wanted.map_or("default", |i| s.opts[o].def.choices[i].text));
            act(&mut s, RIGHT);
        }
        let _ = std::fs::remove_file(path);
        seen
    };
    for sections in [true, false] {
        assert_eq!(words("", sections).into_iter().collect::<Vec<_>>(), ["default", "off", "on"]);
    }
    assert!(words("[picture]\nhost_rt = emulated\n", true).contains("emulated"), "the file's own value is still read and shown");
}

/// Under a heading that says it, the label's beginning is not written again.
#[test]
fn a_label_under_its_heading_is_short() {
    assert_eq!(after_colon("Campo de visão: 3ª pessoa a pé").as_deref(), Some("3ª pessoa a pé"));
    assert_eq!(after_colon("Distância das texturas: tudo").as_deref(), Some("Tudo"));
    assert_eq!(after_colon("Tessellation"), None);
}

/// Online the rain of the wet weathers does nothing, whatever is chosen, and
/// its line says so.
#[test]
fn the_wet_weathers_rain_is_quiet_online() {
    let _held = crate::settings::test_globals();
    let (s, _) = state("chuva-online", "[picture]\nrain_fix = on\n", 0);
    let why = |online| idle_with(&s, option(&s, "rain_fix"), Run { online, ..Run::default() });
    assert_eq!((why(false), why(true)), (None, Some("status.rain_online")));
}
