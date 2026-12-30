//! The settings for whoever shows them outside the F10 menu (Motor FAVELA,
//! 09/12/2026): the rows of the title's own options menu
//! (`crate::menu_jogo`). What each option is and has, a change of one, a
//! quality profile applied whole, and the restart some changes wait for.
//!
//! A change here is what a change in the F10 menu is (`menu::change`, which
//! is that menu's own and is not called from here): the file's value at
//! once, written to the file at once, and given to the title at once or at
//! the next start as the option takes it. The two are kept alike by hand:
//! the F10 menu's note of a restart and its drawing are its own.
//!
//! Nothing here calls into the title. The settings' state is held while
//! the file is written, as the F10 menu holds it: the title's thread that
//! asks its settings manager that frame waits for the writing.

use larp_game::profiles::{self, Follow, Profile};
use larp_game::settings::{Page, Target, When};

use super::{Pick, QUEUED, State};

/// When a change of an option takes effect in this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    /// At once.
    Now,
    /// At once, by a reset of the title's frame.
    Reset,
    /// At the next start of the game.
    Start,
}

/// One option, for a row.
#[derive(Debug, Clone)]
pub struct Row {
    pub key: &'static str,
    /// Its name and what it does, in the layer's language.
    pub label: String,
    pub about: String,
    /// Its choices, as shown.
    pub choices: Vec<String>,
    /// What `default` is, as shown.
    pub default_text: String,
    /// The file's value (`None`: default) and the one this run has.
    pub pick: Option<usize>,
    pub running: Option<usize>,
    pub applies: Applies,
    /// The variable of the environment that fixes it in this run, if one
    /// does: it cannot be changed, and what runs is the variable's value
    /// (`fixed_value`, as given), not the file's.
    pub fixed_by: Option<&'static str>,
    pub fixed_value: Option<String>,
}

/// Why a change was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The settings were not read yet.
    NotLoaded,
    NoSuchKey,
    NoSuchChoice,
    /// A variable of the environment fixes the option in this run.
    Fixed(&'static str),
}

/// What a change did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Changed {
    /// The option had that value already.
    Same,
    /// Changed, taking effect as said.
    To(Applies),
}

fn applies(when: When) -> Applies {
    match when {
        When::Now => Applies::Now,
        When::Reset => Applies::Reset,
        When::Start(_) => Applies::Start,
    }
}

fn text_of(key: &str, part: &str, or: &str) -> String {
    larp_core::i18n::lookup(&format!("setting.{key}.{part}")).unwrap_or(or).to_owned()
}

fn row(s: &State, o: usize) -> Row {
    let opt = &s.opts[o];
    Row {
        key: opt.def.key,
        label: text_of(opt.def.key, "label", opt.def.label),
        about: text_of(opt.def.key, "about", opt.def.about),
        choices: (0..opt.def.choices.len()).map(|i| opt.display_text(Some(i))).collect(),
        default_text: opt.display_text(None),
        pick: opt.wanted,
        running: opt.running,
        applies: applies(opt.when(s.live)),
        fixed_by: fixed_by(opt),
        fixed_value: opt.env.as_ref().map(|(text, _)| text.clone()),
    }
}

/// Every option, in the settings' order.
pub fn rows() -> Vec<Row> {
    let guard = super::state();
    guard.as_ref().map_or_else(Vec::new, |s| (0..s.opts.len()).map(|o| row(s, o)).collect())
}

/// One option by its key.
pub fn row_of(key: &str) -> Option<Row> {
    let guard = super::state();
    let s = guard.as_ref()?;
    s.opts.iter().position(|o| o.def.key == key).map(|o| row(s, o))
}

/// The file's value of option `o` becomes `to`, in the state and in the
/// file's lines (not written here), and is given to the title at once or at
/// the next start. As `menu::change`, but for the writing and the menu's
/// own note.
fn change_in(s: &mut State, o: usize, to: Pick) -> Changed {
    let live = s.live;
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        // FAVELA: as `menu::change`: the file's display mode picked again is applied (the
        // launcher's may be the window's).
        if opt.def.target == Target::DisplayMode && opt.env.is_none() {
            super::ours(opt.def.target, to.map(|i| opt.def.choices[i].value));
        }
        return Changed::Same;
    }
    let def = opt.def;
    opt.wanted = to;
    s.file.set(def.key, to.map_or("default", |i| def.choices[i].text), def.page);
    let opt = &mut s.opts[o];
    let when = opt.when(live);
    match when {
        When::Now | When::Reset if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
        }
        When::Now | When::Reset => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
        }
        When::Start(_) => {}
    }
    // (As the F10 menu does: another upscaler asks the title's TAA again.)
    if def.target == Target::Upscaler
        && live
        && let Some(taa) = s.opts.iter_mut().find(|opt| opt.def.key == "taa")
        && taa.wanted.is_none()
        && taa.running.is_none()
        && taa.env.is_none()
    {
        taa.queued = Some(None);
        QUEUED.store(true, std::sync::atomic::Ordering::Release);
    }
    Changed::To(applies(when))
}

/// The option of `key` and whether it may be changed to `to`.
fn changeable(s: &State, key: &str, to: Pick) -> Result<usize, Refused> {
    let o = s.opts.iter().position(|o| o.def.key == key).ok_or(Refused::NoSuchKey)?;
    let opt = &s.opts[o];
    // FAVELA (22/12): the shape is the resolution's and is never written: the menu's row sets that one.
    if opt.def.target == Target::ScreenShape {
        return Err(Refused::NoSuchKey);
    }
    if to.is_some_and(|i| i >= opt.def.choices.len()) {
        return Err(Refused::NoSuchChoice);
    }
    match fixed_by(opt) {
        Some(var) => Err(Refused::Fixed(var)),
        None => Ok(o),
    }
}

/// The variable that fixes `opt` in this run, if the environment does.
fn fixed_by(opt: &super::Opt) -> Option<&'static str> {
    opt.env.as_ref().map(|_| opt.def.env.unwrap_or("the environment"))
}

/// Writes the file as the state has it, and says so: whether it was.
fn write(s: &mut State, what: &str) -> bool {
    let written = match super::write_file(s) {
        Ok(()) => {
            println!("settings       {what}; written to {}", s.path.display());
            true
        }
        Err(e) => {
            println!("settings       {what}; NOT written to {} ({e})", s.path.display());
            false
        }
    };
    written
}

/// Changes option `key` to `to` (`None`: default; else one of its choices
/// by its place), as the F10 menu would.
pub fn set(key: &str, to: Option<usize>) -> Result<Changed, Refused> {
    let mut guard = super::state();
    let s = guard.as_mut().ok_or(Refused::NotLoaded)?;
    let o = changeable(s, key, to)?;
    let was = s.opts[o].text(s.opts[o].wanted);
    let was_series_s = series_s(s);
    let changed = change_in(s, o, to);
    // (Another console takes the graphics preset along, in the same writing.)
    let followed = match changed {
        Changed::To(_) if s.opts[o].def.target == Target::Console => follow_console_in(s, was_series_s).0,
        _ => Follow::Same,
    };
    // FAVELA (14/12): and XeSS Frame Generation's other line.
    let xess = match changed {
        Changed::To(_) => follow_xess_in(s, o),
        Changed::Same => None,
    };
    if let Changed::To(when) = changed {
        write(s, &format!("{key} {was} -> {} ({when:?}){}{}", s.opts[o].text(to), follow_said(followed), xess_said(xess)));
    }
    Ok(changed)
}

/// FAVELA (14/12): after option `o` changed (the F10 menu, the settings'
/// API), the other line of XeSS Frame Generation it takes along, generator
/// or backend ([`larp_game::settings::xess_follow`], as the launcher writes
/// them), as [`change_in`] changes one (not written here; one a variable
/// fixes is left); the line it set.
pub(super) fn follow_xess_in(s: &mut State, o: usize) -> Option<Line> {
    use larp_game::settings::{FRAME_GENERATION_BACKEND_KEY, FRAME_GENERATOR_KEY, xess_follow};
    let key = s.opts[o].def.key;
    let generator = file_text(s, FRAME_GENERATOR_KEY);
    let backend = file_text(s, FRAME_GENERATION_BACKEND_KEY);
    let (other, text) = xess_follow(key, generator.as_deref(), backend.as_deref())?;
    let p = s.opts.iter().position(|x| x.def.key == other)?;
    let pick = match text {
        Some(t) => super::parse(s.opts[p].def, t)?,
        None => None,
    };
    changeable(s, other, pick).ok()?;
    (change_in(s, p, pick) != Changed::Same).then(|| (other, text.unwrap_or("default"), s.opts[p].def.page))
}

/// What [`follow_xess_in`] did, for the line of the log.
pub(super) fn xess_said(line: Option<Line>) -> String {
    line.map_or_else(String::new, |(key, text, _)| format!("; {key} -> {text} with it (XeSS Frame Generation)"))
}

/// A line of the file another console sets: key, text, the option's page.
pub(super) type Line = (&'static str, &'static str, Page);

/// The launcher's line of the console's profile (`profile = series-x` or
/// `series-s`; `custom`), which says the console and its rays were chosen
/// together.
pub(super) const LAUNCHER_PROFILE_KEY: &str = "profile";

const fn console_name(series_s: bool) -> &'static str {
    if series_s { "series-s" } else { "series-x" }
}

/// After the file's console changed from `was_series_s` (the F10 menu, a
/// row of the title's menu, the file read again): the graphics preset
/// follows it ([`profiles::follow_console`], approved 10/12/2026: a preset
/// of the old console becomes the same preset of the new one; custom stays,
/// with the host's rays off on the Series S). Each option as [`change_in`]
/// changes one (not written here; what the environment fixes is left);
/// and the launcher's `profile` line, if it named the old console, names
/// the new one (as the launcher writes it with the console). Custom options
/// that are, after it, a profile of the new console are remembered as
/// custom in the file ([`profiles::KEPT_KEY`]): going back does not make
/// them the old console's profile. What it did (as it was done: the rays
/// left on when the environment fixes them are no "rays off") and the
/// lines it set. (The file's own lines, `profile` and the one kept, are
/// read in `s.file`: the file read again has to be there first.)
pub(super) fn follow_console_in(s: &mut State, was_series_s: bool) -> (Follow, Vec<Line>) {
    let now = series_s(s);
    let mut follow = profiles::follow_console(was_series_s, now, |key| value_in(s, key));
    let mut set = Vec::new();
    for (key, text) in profiles::follow_lines(follow, now) {
        let Some((o, pick)) = s.opts.iter().position(|o| o.def.key == key).and_then(|o| Some((o, super::parse(s.opts[o].def, text)?))) else {
            continue;
        };
        if changeable(s, key, pick).is_ok() && change_in(s, o, pick) != Changed::Same {
            set.push((key, text, s.opts[o].def.page));
        }
    }
    // (The rays a variable of the environment fixes stay on: custom kept.)
    if follow == Follow::CustomRaysOff && !set.iter().any(|(key, _, _)| *key == larp_game::settings::HOST_RT_KEY) {
        follow = Follow::Custom;
    }
    if let Some(kept) = profiles::follow_kept(follow, now, |key| value_in(s, key))
        && !profiles::kept_is(file_line(s, profiles::KEPT_KEY).as_deref(), kept)
    {
        s.file.set(profiles::KEPT_KEY, kept, Page::Picture);
        set.push((profiles::KEPT_KEY, kept, Page::Picture));
    }
    if follow != Follow::Same
        && file_line(s, LAUNCHER_PROFILE_KEY).is_some_and(|value| value.eq_ignore_ascii_case(console_name(was_series_s)))
    {
        s.file.set(LAUNCHER_PROFILE_KEY, console_name(now), Page::Picture);
        set.push((LAUNCHER_PROFILE_KEY, console_name(now), Page::Picture));
    }
    (follow, set)
}

/// The value of `key`'s last line in the file's lines (as the start reads
/// a key), for a line that is no option: none without one.
fn file_line(s: &State, key: &str) -> Option<String> {
    let mut value = None;
    for e in s.file.entries().filter(|e| e.key == key) {
        value = Some(e.value.to_owned());
    }
    value
}

/// [`profiles::KEPT_KEY`] says nothing in the file's lines (not written
/// here): whether it said something before.
fn forget_kept(s: &mut State) -> bool {
    if profiles::kept_is(file_line(s, profiles::KEPT_KEY).as_deref(), profiles::KEPT_NONE) {
        return false;
    }
    s.file.set(profiles::KEPT_KEY, profiles::KEPT_NONE, Page::Picture);
    true
}

/// A key's text for the profiles: an option's as [`file_text`] has it,
/// else the file's line ([`profiles::KEPT_KEY`]).
fn value_in(s: &State, key: &str) -> Option<String> {
    file_text(s, key).or_else(|| file_line(s, key))
}

/// What [`follow_console_in`] did, for the line of the log.
pub(super) fn follow_said(follow: Follow) -> String {
    match follow {
        Follow::Same => String::new(),
        Follow::Profile(p) => format!("; the graphics preset {} follows the console", p.name()),
        Follow::CustomRaysOff => "; custom graphics kept, the host's rays off on the Series S".to_owned(),
        Follow::Custom => "; custom graphics kept as they are".to_owned(),
    }
}

/// What [`follow_console_in`] did, for the player (the F10 menu's note):
/// empty when there is nothing to say.
pub(super) fn follow_note(follow: Follow) -> String {
    match follow {
        Follow::Profile(p) => larp_core::i18n::format("menu.note.console_preset", &[&larp_core::i18n::text(&format!("game_menu.profile.{}", p.name()))]),
        Follow::CustomRaysOff => larp_core::i18n::text("menu.note.console_custom_rays_off").to_owned(),
        Follow::Same | Follow::Custom => String::new(),
    }
}

/// The choice option `key` is as it stands, by its text in the file's
/// words: what the environment fixes if it does, else the file's pick, else
/// what its default is when that is one of its choices (`default` when it
/// is not: the title's own value, or the card's best).
pub fn chosen(key: &str) -> Option<String> {
    let guard = super::state();
    let opt = guard.as_ref()?.opts.iter().find(|o| o.def.key == key)?;
    Some(match &opt.env {
        // (A variable may give a choice by its number: the choice of that value.)
        Some((text, value)) => opt.def.choices.iter().find(|c| (c.value - *value).abs() < 1e-4).map_or_else(|| text.trim().to_ascii_lowercase(), |c| c.text.to_owned()),
        None => effective(opt, opt.wanted).map_or("default", |i| opt.def.choices[i].text).to_owned(),
    })
}

/// [`set`] by the choice's text in the file's words (`default` for the
/// default).
pub fn set_text(key: &str, text: &str) -> Result<Changed, Refused> {
    let to = if text.eq_ignore_ascii_case("default") {
        None
    } else {
        let def = larp_game::settings::SETTINGS.iter().find(|d| d.key == key).ok_or(Refused::NoSuchKey)?;
        Some(def.choices.iter().position(|c| c.text.eq_ignore_ascii_case(text)).ok_or(Refused::NoSuchChoice)?)
    };
    set(key, to)
}

/// FAVELA (20/12): F9: the FPS counter goes on to the view after the one that
/// shows (none, simple, detailed, full), and the choice is kept as the F10
/// menu keeps one: in the file a moment later, with whatever else changed
/// then, every other line as the disk has it (`menu::save_later`). The word
/// shown now.
pub fn next_fps_view() -> &'static str {
    use larp_gpu::overlay::perf;
    let next = perf::after(perf::view());
    let mut guard = super::state();
    let found = guard.as_mut().and_then(|s| {
        let o = s.opts.iter().position(|o| o.def.target == Target::FpsCounter)?;
        let i = s.opts[o].def.choices.iter().position(|c| c.value == f64::from(next))?;
        Some((s, o, i))
    });
    let Some((s, o, i)) = found else {
        // (The settings not read: for this run alone.)
        perf::set(Some(next));
        return "";
    };
    if change_in(s, o, Some(i)) == Changed::Same {
        // (The file had it already, and the start was told to show none.)
        super::ours(Target::FpsCounter, Some(f64::from(next)));
    } else {
        super::menu::save_later(s, std::time::Instant::now());
        super::menu::show_if_open(s);
    }
    s.opts[o].def.choices[i].text
}

/// Whether the console is the Series S: the one the environment fixes, if
/// it does (`LARP_CONSOLE`: the launcher's and the shortcuts' way), else the
/// file's, which the next start is. (A console given on the command line is
/// not known here.)
pub(super) fn series_s(s: &State) -> bool {
    let Some(o) = s.opts.iter().find(|o| o.def.target == Target::Console) else {
        return false;
    };
    let named = |text: &str| matches!(text.trim().to_ascii_lowercase().as_str(), "series-s" | "1");
    match &o.env {
        Some((text, _)) => named(text),
        None => o.wanted.is_some_and(|i| named(o.def.choices[i].text)),
    }
}

/// FAVELA (20/12): an option as this run has it, for the benchmark's result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BenchValue {
    pub key: &'static str,
    /// The choice that runs, as the file writes it; `default`: the title's own, or the layer's.
    pub text: String,
    /// Of a `default` of the title's: the value its own settings have.
    pub title: Option<String>,
}

/// Whether the option says nothing of the picture nor of its time: the language, what is written
/// over the game, how the preparation runs, how the game is played.
fn not_of_the_picture(target: Target) -> bool {
    matches!(
        target,
        Target::Language | Target::FpsCounter | Target::Overlay(_) | Target::PrepCpuLimit | Target::Mechanic(_) | Target::FirstPerson | Target::ScreenShape
    )
}

fn bench_value(opt: &super::Opt) -> BenchValue {
    let key = opt.def.key;
    // (What an option is held at runs, whatever the file says of it.)
    let rays = larp_gpu::host_ray_tracing();
    if let Some(held) = super::held_gi_option(opt.def, opt.written()).or_else(|| super::held_ray_option(opt.def, rays)) {
        return BenchValue { key, text: opt.number(held), title: None };
    }
    let text = match (&opt.env, opt.running) {
        (Some((_, v)), _) => Some(opt.number(*v)),
        (None, Some(i)) => Some(opt.def.choices[i].text.to_owned()),
        (None, None) => None,
    };
    // (The layer's default written out is the default.)
    match text.filter(|t| !opt.def.target.layer_default().is_some_and(|d| d.eq_ignore_ascii_case(t))) {
        Some(text) => BenchValue { key, text, title: None },
        None => BenchValue { key, text: "default".into(), title: opt.def.target.in_block().then_some(opt.title).flatten().map(|v| opt.number(v)) },
    }
}

/// Every option of the picture and of its time as this run has it, by its key's order.
pub fn bench_values() -> Vec<BenchValue> {
    let guard = super::state();
    let Some(s) = guard.as_ref() else { return Vec::new() };
    let mut all: Vec<BenchValue> = s.opts.iter().filter(|o| !not_of_the_picture(o.def.target)).map(bench_value).collect();
    all.sort_by_key(|v| v.key);
    all
}

/// The file's text of a key (`default` for its default).
pub(super) fn file_text(s: &State, key: &str) -> Option<String> {
    let opt = s.opts.iter().find(|o| o.def.key == key)?;
    Some(opt.wanted.map_or("default", |i| opt.def.choices[i].text).to_owned())
}

fn profile_in(s: &State) -> Option<Profile> {
    profiles::matching(series_s(s), |key| file_text(s, key))
}

/// The quality profile the file is, for its console; `None`: custom.
pub fn profile() -> Option<Profile> {
    super::state().as_ref().and_then(profile_in)
}

/// FAVELA (13/12): [`profile`] of a state the caller holds (the F10 menu's).
pub(super) fn profile_of(s: &State) -> Option<Profile> {
    profile_in(s)
}

/// FAVELA (13/12): [`apply_profile`] on a state the caller holds (the F10
/// menu's preset row), written once.
pub(super) fn apply_profile_with_note(s: &mut State, profile: Profile) -> (usize, usize) {
    let (changed, left) = apply_profile_in(s, profile);
    let forgot = forget_kept(s);
    if changed > 0 || forgot {
        write(s, &format!("quality profile {} (F10): {changed} options changed, {left} left as they are", profile.name()));
    }
    (changed, left)
}

/// Every quality option becomes what `profile` says for the file's console:
/// how many changed, and how many it had to leave (fixed by the
/// environment, or a value that is none of the option's).
fn apply_profile_in(s: &mut State, profile: Profile) -> (usize, usize) {
    let (mut changed, mut left) = (0, 0);
    // The quality options, then what goes with the profile (Xbox 360's 720p,
    // ultra performance, no frame generation, 30 fps; the minimum's
    // performance: `profiles::companions`).
    for (key, text) in profiles::values(profile, series_s(s)).iter().chain(profiles::companions(profile)) {
        let pick = s.opts.iter().find(|o| o.def.key == *key).and_then(|o| super::parse(o.def, text));
        match pick.ok_or(Refused::NoSuchChoice).and_then(|pick| changeable(s, key, pick).map(|o| (o, pick))) {
            Ok((o, pick)) => changed += usize::from(change_in(s, o, pick) != Changed::Same),
            Err(_) => left += 1,
        }
    }
    (changed, left)
}

/// Applies a quality profile whole, in one writing of the file: how many
/// options changed and how many were left as they are. A profile chosen is
/// no custom kept through a change of console: that line is forgotten.
pub fn apply_profile(profile: Profile) -> Result<(usize, usize), Refused> {
    let mut guard = super::state();
    let s = guard.as_mut().ok_or(Refused::NotLoaded)?;
    let (changed, left) = apply_profile_in(s, profile);
    let forgot = forget_kept(s);
    if changed > 0 || forgot {
        write(s, &format!("quality profile {}: {changed} options changed, {left} left as they are", profile.name()));
    }
    Ok((changed, left))
}

// ---- the graphics preset (FAVELA, 20/12/2026; the launcher's `Core/Predefinicao.cs` is the other side) ----

/// The file beside the settings file that keeps "my Personalizado": the quality lines as they were when
/// a step was chosen from Custom. The launcher reads and writes the same file in the same format.
pub(super) const MINE_FILE: &str = "meu-personalizado.ini";
/// Its one section.
const MINE_SECTION: &str = "personalizado";

/// How many times the settings file was written by a preset (a test counts: one choice, one writing).
pub(super) static PRESET_WRITES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// What the file's preset is: a step and the switch, below Low, or Custom.
pub(super) fn preset_in(s: &State) -> profiles::Preset {
    profiles::preset_of(series_s(s), |key| file_text(s, key))
}

/// Whether the file has the host's rays on (a `default` is off).
pub(super) fn rt_on(s: &State) -> bool {
    file_text(s, larp_game::settings::HOST_RT_KEY).is_some_and(|t| profiles::canonical(larp_game::settings::HOST_RT_KEY, &t) == "on")
}

/// Where "my Personalizado" is kept.
pub(super) fn mine_path(s: &State) -> std::path::PathBuf {
    s.path.with_file_name(MINE_FILE)
}

/// The quality lines the file has now, in the data's order, `default` for one it does not have.
fn quality_lines(s: &State) -> Vec<(&'static str, String)> {
    profiles::quality_keys().into_iter().map(|key| (key, file_text(s, key).unwrap_or_else(|| "default".to_owned()))).collect()
}

/// The text of the kept Personalizado for these lines.
fn mine_text(lines: &[(&'static str, String)]) -> String {
    let mut text = String::from(
        "; Meu Personalizado: as opcoes de qualidade como estavam quando escolhi uma pre-definicao (20/12/2026).\n\
         ; O lancador e o menu F10 leem este arquivo em \"Voltar ao meu Personalizado\". Mesmas chaves e valores do settings.ini.\n",
    );
    text.push_str(&format!("[{MINE_SECTION}]\n"));
    for (key, value) in lines {
        text.push_str(&format!("{key} = {value}\n"));
    }
    text
}

/// Keeps the quality lines the file has now, whole, through a new file put in its place.
fn save_mine(s: &State) -> std::io::Result<()> {
    let path = mine_path(s);
    let new = path.with_extension("ini.menu");
    std::fs::write(&new, mine_text(&quality_lines(s)))?;
    std::fs::rename(&new, &path)
}

/// The kept Personalizado, or nothing when there is none or it is not whole (every quality key in the
/// data's order, nothing else).
pub(super) fn read_mine(s: &State) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(mine_path(s)) else { return Vec::new() };
    let mut open = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            open = header.trim().eq_ignore_ascii_case(MINE_SECTION);
        } else if open && let Some((key, value)) = line.split_once('=') {
            lines.push((key.trim().to_owned(), value.trim().to_owned()));
        }
    }
    let keys = profiles::quality_keys();
    if lines.len() == keys.len() && lines.iter().map(|(k, _)| k.as_str()).eq(keys.iter().copied()) { lines } else { Vec::new() }
}

/// Every line given becomes the file's, in the state; how many changed and how many it had to leave
/// (fixed by the environment, or a value that is none of the option's). Nothing is written here.
fn apply_lines_in<'a>(s: &mut State, lines: impl IntoIterator<Item = (&'a str, &'a str)>) -> (usize, usize) {
    let (mut changed, mut left) = (0, 0);
    for (key, text) in lines {
        let pick = s.opts.iter().find(|o| o.def.key == key).and_then(|o| super::parse(o.def, text));
        match pick.ok_or(Refused::NoSuchChoice).and_then(|pick| changeable(s, key, pick).map(|o| (o, pick))) {
            Ok((o, pick)) => changed += usize::from(change_in(s, o, pick) != Changed::Same),
            Err(_) => left += 1,
        }
    }
    (changed, left)
}

/// FAVELA (22/12): `lines` (keys and words of the file) set as the F10 menu would, in ONE writing
/// (a section back to its default, and its way back); how many changed and how many were left.
pub(super) fn set_lines<'a>(s: &mut State, lines: impl IntoIterator<Item = (&'a str, &'a str)>, what: &str) -> (usize, usize) {
    let (changed, left) = apply_lines_in(s, lines);
    if changed > 0 {
        write(s, &format!("{what}: {changed} options changed, {left} left as they are"));
    }
    (changed, left)
}

/// One writing of the file, counted.
fn write_preset(s: &mut State, what: &str) {
    PRESET_WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    write(s, what);
}

/// Step `step` with the rays as `rt` says, whole and in ONE writing (the options that remake the
/// picture are queued together: one restart of the frame). From Custom the lines it replaces are kept
/// first in [`MINE_FILE`] (from a step to a step the older ones stay). Only the quality lines: no
/// console, output, upscaler, frame generation, Reflex, HDR, limit, control or voice. Returns what
/// changed and what was left.
pub(super) fn apply_step_with_note(s: &mut State, step: profiles::Step, rt: bool) -> (usize, usize) {
    if preset_in(s) == profiles::Preset::Custom
        && let Err(e) = save_mine(s)
    {
        println!("settings       menu: my Personalizado NOT kept in {} ({e})", mine_path(s).display());
    }
    let set = profiles::step_set(step, rt);
    let (changed, left) = apply_lines_in(s, set.iter().map(|(k, v)| (*k, v.as_str())));
    let forgot = forget_kept(s);
    if changed > 0 || forgot {
        write_preset(s, &format!("graphics preset {} rays {} (F10): {changed} options changed, {left} left as they are", step.name(), if rt { "on" } else { "off" }));
    }
    (changed, left)
}

/// The kept Personalizado written back, only its lines, in ONE writing. `None`: none kept.
pub(super) fn restore_mine_with_note(s: &mut State) -> Option<(usize, usize)> {
    let lines = read_mine(s);
    if lines.is_empty() {
        return None;
    }
    let (changed, left) = apply_lines_in(s, lines.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    let forgot = forget_kept(s);
    if changed > 0 || forgot {
        write_preset(s, &format!("graphics preset: my Personalizado back (F10): {changed} options changed, {left} left as they are"));
    }
    Some((changed, left))
}

/// The quality options that wait for the next opening of the game (their file's value is not what
/// this run has and they only start with it): their places in the state's.
pub(super) fn waits_for_next_open(s: &State) -> Vec<usize> {
    let keys = profiles::quality_keys();
    s.opts
        .iter()
        .enumerate()
        .filter(|(_, o)| keys.contains(&o.def.key))
        .filter(|(_, o)| o.env.is_none() && effective(o, o.wanted) != effective(o, o.running) && matches!(o.when(s.live), When::Start(_)))
        .map(|(i, _)| i)
        .collect()
}

/// The choice a pick is when it runs: its own, or for `default` of one of
/// the layer's options whose default is one of its choices, that choice
/// (the host's rays: off; the console: Series X). `None`: the title's own.
fn effective(opt: &super::Opt, pick: Pick) -> Option<usize> {
    pick.or_else(|| {
        let default = opt.def.target.layer_default()?;
        opt.def.choices.iter().position(|c| c.text.eq_ignore_ascii_case(default))
    })
}

fn restart_pending_in(s: &State) -> bool {
    s.opts
        .iter()
        .any(|o| o.env.is_none() && effective(o, o.wanted) != effective(o, o.running) && matches!(o.when(s.live), When::Start(_)))
}

/// Whether a change waits for the next start of the game.
pub fn restart_pending() -> bool {
    super::state().as_ref().is_some_and(restart_pending_in)
}

/// The process's exit code that asks for the game to be started again (the
/// launcher and `Jogar-BaseNova-SeriesX.cmd` do; the F10 menu's is the same).
pub const RESTART_CODE: u32 = 75;

/// Ends the title so that the game is started again, the safe way: the
/// title is suspended as the console does, a save being written is waited
/// for (`modules::lifecycle::end_title`), and then the process ends with
/// [`RESTART_CODE`]. Returns at once; the end follows within seconds. (The
/// F10 menu's restart comes here too.) Never called with the state's lock
/// held: it takes it.
///
/// Every change is in the file already (each is written as it is made); one
/// whose writing failed is written again here first. If the title is being
/// ended already (the window closed), that end goes on as it is, with its
/// own exit code.
pub fn restart_now() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // (M-F6: the menu's changes of the last moments too.)
    if let Some(s) = super::state().as_mut() {
        super::menu::save_now(s);
        if super::UNWRITTEN.load(std::sync::atomic::Ordering::Relaxed) {
            write(s, "changes not written before");
        }
    }
    println!("settings       the game is to be started again (exit code {RESTART_CODE}), after the title's saves");
    crate::modules::lifecycle::end_title(
        "restart asked for in the settings",
        Box::new(|| {
            let _ = std::io::Write::flush(&mut std::io::stdout());
            // SAFETY: this process, suspended and with its saves at rest:
            // as the title's own end is made, with the code that asks for
            // another start.
            unsafe { TerminateProcess(GetCurrentProcess(), RESTART_CODE) };
        }),
    );
}

/// The state a settings file of `text` makes, put in place ([`bench_values`] reads it).
#[cfg(test)]
pub(crate) fn put_in_place(text: &str) {
    *super::state() = Some(tests::state_of(text));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Opt, file};
    use larp_game::settings::SETTINGS;

    /// A state as the start makes it from `text`, with no title behind it
    /// (nothing is live: the title's options wait for a start).
    pub(super) fn state_of(text: &str) -> State {
        let file = file::File::parse(text);
        let mut opts: Vec<Opt> = SETTINGS.iter().map(|def| Opt { def, wanted: None, running: None, queued: None, title: None, env: None }).collect();
        for e in file.entries() {
            if let Some(o) = opts.iter_mut().find(|o| o.def.key == e.key)
                && let Some(pick) = crate::settings::parse(o.def, e.value)
            {
                o.wanted = pick;
                o.running = pick;
            }
        }
        State { path: std::path::PathBuf::from("not written in tests.ini"), file, opts, menu: Default::default(), manager: None, live: false, applied: false, unread: false }
    }

    fn at(s: &State, key: &str) -> usize {
        s.opts.iter().position(|o| o.def.key == key).expect("the option")
    }

    #[test]
    fn a_change_goes_to_the_state_and_to_the_file_s_lines() {
        let mut s = state_of("[picture]\n; mine\ndirectional_shadow_quality = default\n");
        let o = at(&s, "directional_shadow_quality");
        assert_eq!(change_in(&mut s, o, Some(1)), Changed::To(Applies::Start), "no title: at the next start");
        assert_eq!(s.opts[o].wanted, Some(1));
        assert_eq!(s.opts[o].running, None, "this run keeps what it began with");
        let text = s.file.text();
        assert!(text.contains(&format!("directional_shadow_quality = {}\n", s.opts[o].def.choices[1].text)));
        assert!(text.contains("; mine\n"));
        assert_eq!(change_in(&mut s, o, Some(1)), Changed::Same);
        assert!(restart_pending_in(&s));
        assert_eq!(change_in(&mut s, o, None), Changed::To(Applies::Start));
        assert!(!restart_pending_in(&s), "back to what this run has");
    }

    #[test]
    fn what_cannot_be_changed_is_refused_with_the_reason() {
        let mut s = state_of("");
        assert_eq!(changeable(&s, "no_such_key", None), Err(Refused::NoSuchKey));
        let o = at(&s, "directional_shadow_quality");
        let n = s.opts[o].def.choices.len();
        assert_eq!(changeable(&s, "directional_shadow_quality", Some(n)), Err(Refused::NoSuchChoice));
        assert_eq!(changeable(&s, "directional_shadow_quality", Some(n - 1)), Ok(o));
        assert_eq!(changeable(&s, "directional_shadow_quality", None), Ok(o));
        // Fixed by the environment (an option that has a variable).
        let fixed = s.opts.iter().position(|o| o.def.env.is_some()).expect("an option with a variable");
        let (key, var) = (s.opts[fixed].def.key, s.opts[fixed].def.env.expect("its variable"));
        s.opts[fixed].env = Some(("x".to_owned(), 0.0));
        assert_eq!(changeable(&s, key, None), Err(Refused::Fixed(var)));
    }

    #[test]
    fn a_profile_applied_is_the_profile_the_file_is_and_one_option_off_is_custom() {
        for console in ["series-x", "series-s"] {
            let mut s = state_of(&format!("[layer]\nconsole = {console}\n"));
            assert_eq!(series_s(&s), console == "series-s");
            // (Extreme is shown only with its variable: while it is a
            // placeholder, its lines are ultra's, and the file is ultra.)
            for profile in profiles::shown_with(false).iter().copied() {
                let (_, left) = apply_profile_in(&mut s, profile);
                assert_eq!(left, 0, "{profile:?} on {console}");
                assert_eq!(profile_in(&s), Some(profile), "{profile:?} on {console}");
                // The file's lines say the same to whoever reads the file.
                let again = state_of(&s.file.text());
                assert_eq!(profile_in(&again), Some(profile), "{profile:?} on {console}, read again");
                // Applied twice: nothing changes.
                assert_eq!(apply_profile_in(&mut s, profile), (0, 0));
            }
            // One quality option changed by hand: custom.
            let o = at(&s, "directional_shadow_quality");
            let other = if s.opts[o].wanted == Some(0) { Some(1) } else { Some(0) };
            change_in(&mut s, o, other);
            assert_eq!(profile_in(&s), None, "{console}");
        }
    }

    #[test]
    fn extreme_applies_whole_and_hidden_is_no_profile_of_its_own() {
        for console in ["series-x", "series-s"] {
            let mut s = state_of(&format!("[layer]\nconsole = {console}\n"));
            let (_, left) = apply_profile_in(&mut s, Profile::Extreme);
            assert_eq!(left, 0, "every line of extreme is a choice of its option ({console})");
            let is = profiles::matching_among(profiles::shown_with(false), series_s(&s), |key| file_text(&s, key));
            // Hidden: ultra while extreme is its placeholder, else custom.
            let want = if profiles::extreme_placeholder() { Some(Profile::Ultra) } else { None };
            assert_eq!(is, want, "{console}");
        }
    }

    #[test]
    fn xbox_360_from_the_menu_writes_what_goes_with_it_and_stays_xbox_360() {
        for console in ["series-x", "series-s"] {
            let mut s = state_of(&format!("[layer]\nconsole = {console}\nresolution = 3840x2160\nframe_generation = 2x\nframe_rate = 60\n"));
            let (_, left) = apply_profile_in(&mut s, Profile::Xbox360);
            assert_eq!(left, 0, "{console}");
            assert_eq!(profile_in(&s), Some(Profile::Xbox360), "{console}");
            for (key, want) in profiles::companions(Profile::Xbox360) {
                assert_eq!(file_text(&s, key).as_deref(), Some(*want), "{key} on {console}");
            }
            // The minimum after it: its performance, and the 720p stays (no quality option, not the minimum's).
            apply_profile_in(&mut s, Profile::Minimo);
            assert_eq!(profile_in(&s), Some(Profile::Minimo), "{console}");
            assert_eq!(file_text(&s, "upscaler_mode").as_deref(), Some("performance"), "{console}");
            // High after it writes nothing of the kind.
            let before = file_text(&s, "frame_rate");
            apply_profile_in(&mut s, Profile::High);
            assert_eq!((profile_in(&s), file_text(&s, "frame_rate")), (Some(Profile::High), before), "{console}");
        }
    }

    #[test]
    fn an_option_outside_the_profiles_changes_no_profile() {
        let mut s = state_of("");
        apply_profile_in(&mut s, Profile::Low);
        let outside = SETTINGS.iter().find(|d| d.target.in_block() && !profiles::quality_keys().contains(&d.key) && !d.choices.is_empty()).expect("one");
        let o = at(&s, outside.key);
        change_in(&mut s, o, Some(0));
        assert_eq!(profile_in(&s), Some(Profile::Low));
    }

    #[test]
    fn a_profile_leaves_what_the_environment_fixes_and_says_so() {
        let mut s = state_of("");
        let o = at(&s, "host_rt");
        s.opts[o].env = Some(("off".to_owned(), 0.0));
        assert!(changeable(&s, "host_rt", None).is_err());
        let (_, left) = apply_profile_in(&mut s, Profile::Ultra);
        assert_eq!(left, 1, "the host's rays are the environment's in this run");
        assert_eq!(s.opts[o].wanted, None);
    }

    #[test]
    fn a_row_has_the_option_s_choices_and_where_it_stands() {
        let s = state_of("directional_shadow_quality = medium\n");
        let r = row(&s, at(&s, "directional_shadow_quality"));
        assert_eq!(r.key, "directional_shadow_quality");
        assert_eq!(r.choices.len(), s.opts[at(&s, "directional_shadow_quality")].def.choices.len());
        let medium = s.opts[at(&s, "directional_shadow_quality")].def.choices.iter().position(|c| c.text == "medium");
        assert!(medium.is_some() && r.pick == medium && r.running == medium);
        assert_eq!(r.applies, Applies::Start);
        assert_eq!((r.fixed_by, r.fixed_value.as_deref()), (None, None));
        assert_eq!(RESTART_CODE, 75);
    }

    #[test]
    fn default_of_a_layer_option_is_the_choice_it_runs_and_waits_for_no_restart() {
        // The host's rays at `default` are off: `off` written in its place
        // changes nothing of the next start.
        let mut s = state_of("");
        let o = at(&s, "host_rt");
        let off = s.opts[o].def.choices.iter().position(|c| c.text == "off").expect("off");
        assert_eq!(effective(&s.opts[o], None), Some(off));
        change_in(&mut s, o, Some(off));
        assert!(!restart_pending_in(&s), "default and off are one");
        let on = s.opts[o].def.choices.iter().position(|c| c.text == "on").expect("on");
        change_in(&mut s, o, Some(on));
        assert!(restart_pending_in(&s));
        // A title's option has no such default.
        let quality = at(&s, "directional_shadow_quality");
        assert_eq!(effective(&s.opts[quality], None), None);
    }

    /// FAVELA (14/12): XeSS Frame Generation's two lines follow each other
    /// on F10 as the launcher writes them: the generator XeSS takes the
    /// backend to xess (which waits for the next start), another generator
    /// takes it back to ngx; the backend xess takes the generator to XeSS,
    /// another backend takes it back to its default.
    #[test]
    fn the_generator_xess_and_its_backend_follow_each_other() {
        // The generator asked of `larp_gpu` (global) back to its default
        // however the test ends, a failure included: others read it.
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                larp_gpu::dlssfg::ask_generator(None);
            }
        }
        let _reset = Reset;
        let mut s = state_of("frame_generator = dlss\n");
        let to = |s: &mut State, key: &str, text: Option<&str>| {
            let o = at(s, key);
            let pick = text.map(|t| s.opts[o].def.choices.iter().position(|c| c.text == t).expect("a choice"));
            assert_ne!(change_in(s, o, pick), Changed::Same, "{key}");
            follow_xess_in(s, o)
        };
        let set = to(&mut s, "frame_generator", Some("xess"));
        assert_eq!(set.map(|(k, v, _)| (k, v)), Some(("frame_generation_backend", "xess")));
        assert_eq!((chosen_in(&s, "frame_generator"), chosen_in(&s, "frame_generation_backend")), ("xess", "xess"));
        let backend = at(&s, "frame_generation_backend");
        assert_eq!(s.opts[backend].running, None, "the backend waits for the next start");
        assert!(s.file.text().contains("frame_generation_backend = xess"));
        let set = to(&mut s, "frame_generator", Some("fsr"));
        assert_eq!(set.map(|(k, v, _)| (k, v)), Some(("frame_generation_backend", "ngx")));
        // Picked on the backend's row: the generator comes along, and goes back to its default.
        let set = to(&mut s, "frame_generation_backend", Some("xess"));
        assert_eq!(set.map(|(k, v, _)| (k, v)), Some(("frame_generator", "xess")));
        let generator = at(&s, "frame_generator");
        assert_eq!(s.opts[generator].running, s.opts[generator].wanted, "the generator is taken at once");
        let set = to(&mut s, "frame_generation_backend", Some("streamline"));
        assert_eq!(set.map(|(k, v, _)| (k, v)), Some(("frame_generator", "default")));
        assert_eq!(s.opts[generator].wanted, None);
        // Nothing else takes anything along.
        assert_eq!(to(&mut s, "reflex", Some("off")), None);
        // Read again, the file says the same.
        let again = state_of(&s.file.text());
        assert_eq!((chosen_in(&again, "frame_generator"), chosen_in(&again, "frame_generation_backend")), ("default", "streamline"));
    }

    /// The console of `s` becomes `to`, as [`set`] does it (but for the writing).
    fn console_to(s: &mut State, to: &str) -> (Follow, Vec<Line>) {
        let was = series_s(s);
        let o = at(s, "console");
        let pick = s.opts[o].def.choices.iter().position(|c| c.text == to);
        assert_ne!(change_in(s, o, pick), Changed::Same, "{to}");
        follow_console_in(s, was)
    }

    #[test]
    fn another_console_takes_the_preset_along_and_custom_stays_with_no_rays_on_the_s() {
        // High on the Series X, then the Series S: high, the Series S's own.
        let mut s = state_of("[layer]\nconsole = series-x\nprofile = series-x\n");
        apply_profile_in(&mut s, Profile::High);
        assert_eq!(profile_in(&s), Some(Profile::High));
        let (follow, set) = console_to(&mut s, "series-s");
        assert_eq!(follow, Follow::Profile(Profile::High));
        assert!(series_s(&s));
        assert_eq!(profile_in(&s), Some(Profile::High), "high on the Series S");
        assert_eq!(chosen_in(&s, "host_rt"), "off");
        assert!(set.iter().any(|(k, v, _)| *k == "host_rt" && *v == "off"));
        // The launcher's line of the console's profile names the new one.
        assert!(s.file.text().contains("profile = series-s\n"));
        assert!(set.iter().any(|(k, v, _)| *k == "profile" && *v == "series-s"));
        // Read again, the file says the same.
        assert_eq!(profile_in(&state_of(&s.file.text())), Some(Profile::High));
        // Back to the Series X: high again, with its rays.
        let (follow, _) = console_to(&mut s, "series-x");
        assert_eq!(follow, Follow::Profile(Profile::High));
        assert_eq!(profile_in(&s), Some(Profile::High));
        assert_eq!(chosen_in(&s, "host_rt"), "on");

        // Custom on the Series X with the rays on: kept, rays off on the S.
        let mut s = state_of("[layer]\nconsole = series-x\nprofile = custom\n");
        apply_profile_in(&mut s, Profile::Ultra);
        let shadows = at(&s, "directional_shadow_quality");
        change_in(&mut s, shadows, Some(0));
        assert_eq!(profile_in(&s), None);
        let (follow, set) = console_to(&mut s, "series-s");
        assert_eq!(follow, Follow::CustomRaysOff);
        assert_eq!(set.iter().map(|(k, v, _)| (*k, *v)).collect::<Vec<_>>(), vec![("host_rt", "off")], "nothing else, and `profile = custom` stays");
        assert_eq!(s.opts[shadows].wanted, Some(0), "the player's own value stays");
        assert_eq!(chosen_in(&s, "host_rt"), "off");
        // Back to the X: still custom, the rays are not turned on.
        let (follow, set) = console_to(&mut s, "series-x");
        assert_eq!((follow, set.len()), (Follow::Custom, 0));
        assert_eq!(chosen_in(&s, "host_rt"), "off");
    }

    #[test]
    fn high_on_the_x_with_the_rays_off_by_hand_comes_back_from_the_s_with_the_rays_off() {
        // The Series X's high with only the rays off: custom on the X, and
        // exactly the Series S's high.
        let mut s = state_of("[layer]\nconsole = series-x\nprofile = series-x\n");
        apply_profile_in(&mut s, Profile::High);
        let rays = at(&s, "host_rt");
        let off = s.opts[rays].def.choices.iter().position(|c| c.text == "off");
        change_in(&mut s, rays, off);
        assert_eq!(profile_in(&s), None);
        let (follow, set) = console_to(&mut s, "series-s");
        assert_eq!(follow, Follow::Custom);
        assert_eq!(profile_in(&s), Some(Profile::High), "the Series S's high");
        // Remembered as custom kept, in the file.
        assert!(set.iter().any(|(k, v, _)| *k == profiles::KEPT_KEY && *v == "high.series-s"));
        assert!(s.file.text().contains("graphics_custom_kept = high.series-s\n"));
        // Back to the X: custom still, the rays stay off.
        let (follow, set) = console_to(&mut s, "series-x");
        assert_eq!(follow, Follow::Custom);
        assert_eq!(chosen_in(&s, "host_rt"), "off");
        assert_eq!(profile_in(&s), None);
        assert!(set.iter().all(|(k, _, _)| *k != "host_rt"));
        assert!(s.file.text().contains("graphics_custom_kept = none\n"));
        // The same from the file read at a start.
        let mut s = state_of(&s.file.text());
        let (follow, _) = console_to(&mut s, "series-s");
        assert_eq!(follow, Follow::Custom);
        let mut s = state_of(&s.file.text());
        assert_eq!(console_to(&mut s, "series-x").0, Follow::Custom);
        assert_eq!(chosen_in(&s, "host_rt"), "off");
        // A preset chosen on the S forgets it: then back on the X it is the
        // X's high, rays on.
        let mut s = state_of("[layer]\nconsole = series-s\ngraphics_custom_kept = high.series-s\n");
        apply_profile_in(&mut s, Profile::High);
        assert!(forget_kept(&mut s));
        assert!(!forget_kept(&mut s), "once");
        assert_eq!(console_to(&mut s, "series-x").0, Follow::Profile(Profile::High));
        assert_eq!(chosen_in(&s, "host_rt"), "on");
    }

    #[test]
    fn rays_the_environment_fixes_are_not_said_to_go_off() {
        let mut s = state_of("[layer]\nconsole = series-x\nprofile = custom\n");
        apply_profile_in(&mut s, Profile::Ultra);
        let shadows = at(&s, "directional_shadow_quality");
        change_in(&mut s, shadows, Some(0));
        let rays = at(&s, "host_rt");
        s.opts[rays].env = Some(("on".to_owned(), 1.0));
        let (follow, set) = console_to(&mut s, "series-s");
        assert_eq!(follow, Follow::Custom, "the rays stay on: nothing to say of them");
        assert!(set.iter().all(|(k, _, _)| *k != "host_rt"));
        assert_eq!(follow_note(follow), "");
    }

    #[test]
    fn a_console_fixed_by_the_environment_takes_nothing_along() {
        let mut s = state_of("[layer]\nconsole = series-x\n");
        apply_profile_in(&mut s, Profile::Ultra);
        let o = at(&s, "console");
        s.opts[o].env = Some(("series-x".to_owned(), 0.0));
        // (The file's console changes, as the file read again would have it;
        // the run's is the environment's: the same.)
        let was = series_s(&s);
        s.opts[o].wanted = Some(1);
        assert_eq!(follow_console_in(&mut s, was), (Follow::Same, Vec::new()));
        assert_eq!(profile_in(&s), Some(Profile::Ultra));
        assert_eq!(follow_said(Follow::Same), "");
    }

    fn chosen_in(s: &State, key: &str) -> &'static str {
        let opt = &s.opts[at(s, key)];
        effective(opt, opt.wanted).map_or("default", |i| opt.def.choices[i].text)
    }

    #[test]
    fn the_console_is_the_environment_s_if_it_fixes_one_else_the_file_s() {
        let mut s = state_of("[layer]\nconsole = series-s\n");
        assert!(series_s(&s));
        let o = at(&s, "console");
        s.opts[o].env = Some(("series-x".to_owned(), 0.0));
        assert!(!series_s(&s), "LARP_CONSOLE wins over the file");
        s.opts[o].env = Some(("1".to_owned(), 1.0));
        assert!(series_s(&s));
        assert!(!series_s(&state_of("")), "no line: a Series X");
    }

    #[test]
    fn a_ray_option_held_with_the_rays_too_waits_for_no_restart() {
        // FAVELA: held at its least at every start, with the host's rays or without
        // (`HELD_WITH_RAYS_TOO`), so a change of it in a run with the title's hooks offers no
        // restart that would change nothing.
        for key in larp_game::settings::HELD_WITH_RAYS_TOO {
            let mut s = state_of("");
            s.live = true;
            let o = at(&s, key);
            let last = s.opts[o].def.choices.len() - 1;
            assert_eq!(change_in(&mut s, o, Some(last)), Changed::To(Applies::Now), "{key}");
            assert!(!restart_pending_in(&s), "{key}");
            assert_eq!(row(&s, o).applies, Applies::Now, "{key}");
        }
    }
}
