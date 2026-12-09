//! The menu over the game (FAVELA's, drawn by `larp_gpu::menu`): the mods of
//! the story mode first ([`crate::mods`]), then the settings.
//!
//! toggled with F10, driven by a pad's d-pad or left stick, A and B, X and Y
//! and the shoulders, or by the keyboard's arrows, Enter, Escape, Delete,
//! F12, Tab and the page keys (`crate::modules::gameinput` gives the buttons
//! held at each of its polls). While it is open, and until everything is let
//! go after it closes, the title is given no pad or keyboard input.
//!
//! Left and right change the chosen option. One that takes effect at once is
//! set as it changes. One that has the title make its picture again, which
//! can hold the game for seconds, or that waits for a restart, is set with
//! A or Enter: going past its values sets none of them.
//!
//! F12 or Y, twice, starts the game again with what the file now says: the
//! process ends with [`RESTART_CODE`], and what started it starts it anew.

use std::time::{Duration, Instant};

use larp_game::settings::{Page, Setting, Target, When};
use larp_gpu::menu::{self, Icon, Line, Screen, Tab};
use larp_gpu::overlay::Tone;

use super::{Pick, QUEUED, State, file, save, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// The chosen option back to its default.
pub const DEFAULT: u32 = 0x200;
/// The game again, with what the file says.
pub const RESTART: u32 = 0x400;

/// The process's exit code that asks for the game to be started again
/// (`Jogar-BaseNova-SeriesX.cmd` does).
const RESTART_CODE: u32 = 75;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);

/// The tab of the mods ([`crate::mods`]): the first, and the one the menu
/// opens on. Its lines are no options of the file's.
const MODS_TAB: usize = 0;

/// The tabs: each's name (a key of the locales) and picture.
const TABS: [(&str, Icon); 10] = [
    ("menu.tab.mods", Icon::Mods),
    ("menu.tab.nvidia", Icon::Upscaling),
    ("menu.tab.image", Icon::Image),
    ("menu.tab.light", Icon::Light),
    ("menu.tab.geometry", Icon::Geometry),
    ("menu.tab.textures", Icon::Textures),
    ("menu.tab.water", Icon::Water),
    ("menu.tab.ray_tracing", Icon::RayTracing),
    ("menu.tab.speed", Icon::Speed),
    ("menu.tab.screen", Icon::Screen),
];

/// The tab an option is in, by its key. An option not named here is in the
/// picture's.
fn tab_of(key: &str) -> usize {
    1 + settings_tab_of(key)
}

/// [`tab_of`] among the tabs of the settings alone (the first of them 0).
fn settings_tab_of(key: &str) -> usize {
    match key {
        "upscaler" | "upscaler_mode" | "upscaler_sharpening" | "frame_generation" | "frame_generator" | "dlss5" | "reflex" => 0,
        "ambient_light"
        | "directional_shadow_quality"
        | "global_illumination_quality"
        | "lighting_quality"
        | "local_shadow_quality"
        | "mirror_quality"
        | "reflection_quality"
        | "directional_screen_space_shadow_quality"
        | "alpha_transmission"
        | "subsurface_scatter_quality"
        | "ssro_sample_count"
        | "world_height_shadow_quality" => 2,
        k if k.starts_with("shadow_") => 2,
        "tessellation"
        | "damage_models_enabled"
        | "decal_quality"
        | "fur_display_quality"
        | "grass_lod"
        | "hair_gpu_memory_budget"
        | "hair_simulation_quality"
        | "lod_scale"
        | "small_cull_threshold"
        | "pom_quality"
        | "tree_quality"
        | "tree_tessellation_enabled"
        | "imposter_quality"
        | "vehicle_lod_bias"
        | "vehicle_hd_count" => 3,
        "texture_detail" | "texture_quality" | "decoration_resolution_shift" | "max_tex_upgrades_per_frame"
        | "texture_streaming_quality" | "manual_mip_bias" => 4,
        k if k.starts_with("tex_lod_scale_") || k.ends_with("_max_texture_quality") => 4,
        "particle_quality" | "deepsurface_quality" => 5,
        k if k.starts_with("water_") || k.starts_with("volumetrics_") => 5,
        "bvh_quality" | larp_game::settings::HOST_RT_KEY => 6,
        k if k.starts_with("rt_") => 6,
        "console" | "frame_rate" | "desired_fps" | "sync_interval" | "graphics_quality_preset" | "async_compute_enabled"
        | "transfer_queues_enabled" | "vrs_enabled" => 7,
        "fps_counter" | "resolution" | "borderless" | "language" => 8,
        _ => 1,
    }
}

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    tab: usize,
    /// Per tab: the option the cursor is on.
    cursor: [usize; TABS.len()],
    /// While a value is being chosen and not set: its index in the option's
    /// picks (0 the default).
    edit: Option<usize>,
    /// The restart was asked for once: a second time makes it.
    restart: bool,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing until all is let go.
    swallow: bool,
    /// A line for the next screen (a refused change).
    note: Option<String>,
}

/// The options of tab `tab`, by index into the state's: those whose effect
/// is known first.
fn on_tab(s: &State, tab: usize) -> Vec<usize> {
    let mut list: Vec<usize> = (0..s.opts.len()).filter(|&i| tab_of(s.opts[i].def.key) == tab).collect();
    list.sort_by_key(|&i| s.opts[i].def.page == Page::Untested);
    list
}

/// Where `pick` stands in an option's picks: the default first.
fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the menu is shown (mouse and keyboard lets the mouse go while it is).
pub fn is_open() -> bool {
    state().as_ref().is_some_and(|s| s.menu.open)
}

/// The menu's share of a poll of the input: `held`, the actions held now,
/// and whether anything at all is pressed. True if the title is to get no
/// input from this poll.
pub fn input(held: u32, anything: bool) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let pressed = held & !s.menu.held;
    s.menu.held = held;
    if pressed & TOGGLE != 0 {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.swallow = false;
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        if s.menu.swallow && anything {
            return true;
        }
        s.menu.swallow = false;
        return false;
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    }
    true
}

fn close(s: &mut State) {
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.restart = false;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.swallow = true;
    menu::hide();
}

fn act_on(s: &mut State, act: u32) {
    s.menu.note = None;
    let asked = std::mem::take(&mut s.menu.restart);
    if act & RESTART != 0 {
        s.menu.edit = None;
        if asked {
            restart();
        }
        s.menu.restart = true;
        return;
    }
    if asked && act & BACK != 0 {
        return;
    }
    let tabs = TABS.len();
    if act & (PREV_PAGE | NEXT_PAGE) != 0 {
        s.menu.edit = None;
        s.menu.tab = (s.menu.tab + if act & NEXT_PAGE != 0 { 1 } else { tabs - 1 }) % tabs;
        return;
    }
    let tab = s.menu.tab;
    if tab == MODS_TAB {
        return act_on_mods(s, act);
    }
    let list = on_tab(s, tab);
    let at = s.menu.cursor[tab].min(list.len().saturating_sub(1));
    if act & BACK != 0 {
        if s.menu.edit.take().is_none() {
            close(s);
        }
        return;
    }
    let Some(&o) = list.get(at) else { return };
    if act & (UP | DOWN) != 0 {
        s.menu.edit = None;
        s.menu.cursor[tab] = (at + if act & DOWN != 0 { 1 } else { list.len() - 1 }) % list.len();
        return;
    }
    if let Some(var) = s.opts[o].def.env.filter(|_| s.opts[o].env.is_some()) {
        s.menu.note = Some(larp_core::i18n::format("menu.note.fixed_by_env", &[&var]));
        return;
    }
    let stands = index(s.opts[o].wanted);
    if act & DEFAULT != 0 {
        s.menu.edit = None;
        change(s, o, None);
    } else if act & (LEFT | RIGHT) != 0 {
        let n = s.opts[o].def.choices.len() + 1;
        let to = (s.menu.edit.unwrap_or(stands) + if act & RIGHT != 0 { 1 } else { n - 1 }) % n;
        if s.opts[o].when(s.live) == When::Now {
            change(s, o, pick(to));
        } else {
            s.menu.edit = (to != stands).then_some(to);
        }
    } else if act & CONFIRM != 0
        && let Some(e) = s.menu.edit.take()
    {
        change(s, o, pick(e));
    }
}

/// The actions on the tab of the mods: up and down move, A (or left and
/// right) switches the chosen mod or does it once, X switches all off.
fn act_on_mods(s: &mut State, act: u32) {
    use larp_core::i18n::{format, text};
    if act & BACK != 0 {
        close(s);
        return;
    }
    let n = crate::mods::MODS.len();
    let at = s.menu.cursor[MODS_TAB].min(n.saturating_sub(1));
    if act & (UP | DOWN) != 0 {
        s.menu.cursor[MODS_TAB] = (at + if act & DOWN != 0 { 1 } else { n - 1 }) % n;
    } else if act & DEFAULT != 0 {
        let off = crate::mods::all_off();
        s.menu.note = Some(format("mods.note.all_off", &[&off]));
    } else if act & (CONFIRM | LEFT | RIGHT) != 0
        && let Err(why) = crate::mods::press(at)
    {
        s.menu.note = Some(text(mod_state_text(why)).to_owned());
    }
}

/// The locales' key for why a mod is as it is.
fn mod_state_text(state: crate::mods::State) -> &'static str {
    use crate::mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
    match state {
        Off => "mods.status.off",
        NoTitle => "mods.status.no_title",
        OtherBuild => "mods.status.other_build",
        Waiting => "mods.status.waiting",
        Ready => "mods.status.ready",
    }
}

/// The mods as lines of the screen.
fn mod_lines() -> Vec<Line> {
    use crate::mods::{Kind, State as Mod};
    use larp_core::i18n::text;
    crate::mods::shown()
        .iter()
        .map(|m| Line {
            label: text(&format!("mods.{}.label", m.key)).to_owned(),
            value: text(match (m.kind, m.on) {
                (Kind::Once, _) => "mods.value.once",
                (Kind::Switch, true) => "menu.choice.on",
                (Kind::Switch, false) => "menu.choice.off",
            })
            .to_owned(),
            choosing: false,
            about: text(&format!("mods.{}.about", m.key)).to_owned(),
            status: text(mod_state_text(m.state)).to_owned(),
            seal: String::new(),
            tone: match m.state {
                Mod::Ready => Tone::Now,
                Mod::Waiting | Mod::NoTitle => Tone::Later,
                Mod::Off | Mod::OtherBuild => Tone::Fixed,
            },
        })
        .collect()
}

/// Ends the process so that it is started again. Every change is in the
/// file already ([`change`]).
fn restart() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    println!("settings       menu: the game is started again (exit code {RESTART_CODE})");
    let _ = std::io::Write::flush(&mut std::io::stdout());
    // SAFETY: this process. As the title's own end is made
    // (`crate::modules::lifecycle`): no thread of it runs on.
    unsafe { TerminateProcess(GetCurrentProcess(), RESTART_CODE) };
    std::process::exit(RESTART_CODE as i32)
}

/// The file's value of option `o` becomes `to`: written to the file at
/// once, and given to the title at once or at the next start.
fn change(s: &mut State, o: usize, to: Pick) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) => format!("at the next start ({why})"),
    };
    // Another console, or the host's rays, are nothing until the restart: it is asked for at once.
    let value = |pick: Pick| pick.map_or(0.0, |i| def.choices[i].value);
    let note = match def.target {
        Target::Console => Some("menu.note.restart_console"),
        Target::HostRt => Some("menu.note.restart_host_rt"),
        _ => None,
    };
    if let Some(note) = note.filter(|_| value(to) != value(opt.running)) {
        s.menu.restart = true;
        s.menu.note = Some(larp_core::i18n::format(note, &[&opt.display_text(to)]));
    }
    println!(
        "settings       menu: {} {} -> {}, {when}; {saved}",
        def.key,
        was,
        opt.text(to)
    );
    if def.target == Target::Upscaler
        && s.live
        && let Some(taa) = s.opts.iter_mut().find(|opt| opt.def.key == "taa")
        && taa.wanted.is_none()
        && taa.running.is_none()
        && taa.env.is_none()
    {
        taa.queued = Some(None);
        QUEUED.store(true, std::sync::atomic::Ordering::Release);
    }
}

fn when_text(when: When) -> (&'static str, Tone) {
    match when {
        When::Now => (larp_core::i18n::text("menu.when.now"), Tone::Now),
        When::Reset => (larp_core::i18n::text("menu.when.reset"), Tone::Later),
        When::Start(_) => (larp_core::i18n::text("menu.when.start"), Tone::Later),
    }
}

fn setting_label(def: &Setting) -> &str {
    let key = format!("setting.{}.label", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.label)
}

fn setting_about(def: &Setting) -> &str {
    let key = format!("setting.{}.about", def.key);
    larp_core::i18n::lookup(&key).unwrap_or(def.about)
}

/// The options whose value in the file waits for a restart.
fn waiting(s: &State) -> usize {
    s.opts
        .iter()
        .filter(|o| o.env.is_none() && o.wanted != o.running && matches!(o.when(s.live), When::Start(_)))
        .count()
}

/// Option `o` as a line of the screen; `edit`, the value being chosen.
fn line(s: &State, o: usize, edit: Option<usize>) -> Line {
    let opt = &s.opts[o];
    let mut line = Line {
        label: setting_label(opt.def).to_owned(),
        value: opt.display_text(edit.map_or(opt.wanted, pick)),
        choosing: edit.is_some(),
        about: setting_about(opt.def).to_owned(),
        status: String::new(),
        seal: String::new(),
        tone: Tone::Now,
    };
    if let (Some((text, _)), Some(var)) = (&opt.env, opt.def.env) {
        line.value = text.clone();
        line.seal = larp_core::i18n::format("menu.effect.env", &[&var, text]);
        line.tone = Tone::Fixed;
        return line;
    }
    let when = opt.when(s.live);
    line.status = if s.manager.is_none() && opt.def.target.in_block() {
        larp_core::i18n::text("menu.status.no_hooks").to_owned()
    } else if opt.wanted != opt.running && matches!(when, When::Start(_)) {
        larp_core::i18n::format("menu.status.this_run", &[&opt.display_text(opt.running)])
    } else {
        super::status(opt.def)
    };
    line.tone = when_text(when).1;
    line.seal = file::when_localized(when);
    if opt.def.page == Page::Untested {
        line.seal = format!("{}  ({})", line.seal, larp_core::i18n::text("menu.seal.untested"));
    }
    line
}

/// The screen for the menu as it stands, shown from the next present.
fn show(s: &State) {
    use larp_core::i18n::{format, text};
    let tab = s.menu.tab;
    let mods = tab == MODS_TAB;
    let list = if mods { Vec::new() } else { on_tab(s, tab) };
    let lines: Vec<Line> = if mods {
        mod_lines()
    } else {
        let at = s.menu.cursor[tab].min(list.len().saturating_sub(1));
        list.iter().enumerate().map(|(i, &o)| line(s, o, s.menu.edit.filter(|_| i == at))).collect()
    };
    let at = s.menu.cursor[tab].min(lines.len().saturating_sub(1));
    let note = if let Some(note) = &s.menu.note {
        Some((note.clone(), if s.menu.restart { Tone::Later } else { Tone::Fixed }))
    } else if s.menu.restart {
        Some((text("menu.note.restart_ask").to_owned(), Tone::Later))
    } else if s.menu.edit.is_some() {
        Some((text("menu.note.unchosen").to_owned(), Tone::Value))
    } else {
        match waiting(s) {
            0 => None,
            n => Some((format("menu.note.restart_pending", &[&n]), Tone::Later)),
        }
    };
    menu::show(Screen {
        title: text("menu.title").to_owned(),
        tabs: TABS.iter().map(|&(name, icon)| Tab { name: text(name).to_owned(), icon }).collect(),
        tab,
        lines,
        at,
        note,
        hints: text(if mods {
            "menu.hints.mods"
        } else if s.menu.edit.is_some() {
            "menu.hints.edit"
        } else {
            "menu.hints.browse"
        })
        .to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use super::{MODS_TAB, TABS, mod_state_text, tab_of};
    use larp_game::settings::SETTINGS;

    #[test]
    fn every_tab_has_options_and_every_name_a_text() {
        for (tab, (name, _)) in TABS.iter().enumerate() {
            // (the mods' tab has the mods, not options of the file's)
            assert!(tab == MODS_TAB || SETTINGS.iter().any(|s| tab_of(s.key) == tab), "{name} has no option");
            assert!(larp_core::i18n::lookup(name).is_some(), "{name} has no text");
        }
        assert!(SETTINGS.iter().all(|s| tab_of(s.key) != MODS_TAB));
        assert_eq!(tab_of("rt_local_shadows"), 7);
        assert_eq!(tab_of("shadow_soft_shadows"), 3);
        assert_eq!(tab_of("vehicle_max_texture_quality"), 5);
        assert_eq!(tab_of("gamma"), 2);
    }

    #[test]
    fn every_state_of_a_mod_and_every_text_of_its_tab_is_said() {
        use crate::mods::State::{NoTitle, Off, OtherBuild, Ready, Waiting};
        let mut said = std::collections::HashSet::new();
        for state in [Off, NoTitle, OtherBuild, Waiting, Ready] {
            let key = mod_state_text(state);
            assert!(said.insert(key), "{key} twice");
            assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
        }
        for key in ["menu.hints.mods", "mods.value.once", "mods.note.all_off"] {
            assert!(larp_core::i18n::lookup(key).is_some(), "{key} has no text");
        }
    }
}
