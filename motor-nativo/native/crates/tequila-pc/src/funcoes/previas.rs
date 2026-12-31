//! The launcher's previews, taken in the game: with `LARP_PREVIEW_CAPTURE` set, once the player has
//! been in the world for a while, standing where the save left them, every value of every option of
//! the list is set, one after another, the way the menu tries one ([`settings::try_pick`]: the file
//! is not written), and a photo of the picture is taken once it has settled. Then the square of each
//! option where its values differ most (or a fixed one) is cut out of every photo
//! ([`super::recorte`]) and written beside a small photo of the whole picture and a `.json` that
//! names them, for the launcher's preview panel. The options are put back as they were.
//!
//! For a run on a COPY of the saves and of the settings only (the launcher's "Gerar previas"). The
//! photos are of the player's own copy of the game and stay on the player's PC: never in a package.
//!
//! `LARP_PREVIEW_CAPTURE`: the items, joined with `,`: `todas` (every item of [`items`]), an item's
//! name, or `key=value` for an option that needs a restart ([`RESTART`]): the run was started with
//! that value in the settings file, and one photo of it is taken (another run takes the next value;
//! the square is made again from the values photographed so far).
//! `LARP_PREVIEW_CAPTURE_DIR`: where they go (else `%LOCALAPPDATA%\FAVELA\previas`).
//! `LARP_PREVIEW_CAPTURE_ESPERA` (seconds in the world before the first, default 40).
//! `LARP_PREVIEW_CAPTURE_PASSO_MS` (the wait after a change that takes effect at once, default 2000;
//! a frame reset's is 2500 more). `LARP_PREVIEW_CAPTURE_CALMA=0`: the crowd and the traffic are left
//! as they are (else 0% while the photos are taken).
//!
//! The title's idle camera (after a while without input) would move the picture: the title's script
//! tick ends it as soon as it is there (`scene/ferramenta.rs`), and an item photographed while it was
//! is taken again.
//!
//! Taken over from the FAVELA engine that translates the title (`larp-hle`, `preview_capture.rs`,
//! GPL-3.0-or-later): the same items, files and words.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use larp_game::settings::{SETTINGS, Setting, When};

use super::bench::motor;
use super::recorte::{self as preview, Crop, Luma, Region, Rule};
use crate::settings;

/// The most values of one option photographed: more are thinned out evenly
/// (the first and the last kept); the launcher shows the nearest.
pub const MOST_VALUES: usize = 7;
/// The width of the small photo of the whole picture beside each square.
pub const WHOLE_WIDTH: u32 = 1280;
/// How long a photo may take to be written.
const PHOTO_WAIT: Duration = Duration::from_secs(30);
/// The items run again at most this many times when the camera moved.
const AGAIN: u32 = 2;

/// The keys whose detail streams in after a change: given more time.
const STREAMING: &[&str] = &["texture", "tex_", "lod", "grass", "tree", "imposter", "mip", "decal"];

/// An option of the title's or ours, with how its square is placed.
struct Covered {
    key: &'static str,
    rule: Rule,
}

const fn most(region: Region, side: f32) -> Rule {
    Rule::MostDifferent { region, side }
}

/// Every option the launcher shows a preview of, but the picture's mode and
/// its upscaler (made in [`items`]) and those that need a restart (one run
/// a value, by `key=value`, see [`RESTART`]).
const COVERED: &[Covered] = &[
    Covered { key: "texture_quality", rule: most(Region::GROUND, 0.16) },
    Covered { key: "texture_detail", rule: most(Region::GROUND, 0.16) },
    Covered { key: "manual_mip_bias", rule: most(Region::GROUND, 0.16) },
    Covered { key: "directional_shadow_quality", rule: most(Region::GROUND, 0.25) },
    Covered { key: "local_shadow_quality", rule: most(Region::ALL, 0.25) },
    Covered { key: "shadow_soft_shadows", rule: most(Region::GROUND, 0.22) },
    Covered { key: "directional_screen_space_shadow_quality", rule: most(Region::GROUND, 0.22) },
    Covered { key: "world_height_shadow_quality", rule: most(Region::ALL, 0.35) },
    Covered { key: "shadow_grass_shadows", rule: most(Region::GROUND, 0.25) },
    Covered { key: "shadow_long_shadows", rule: most(Region::ALL, 0.35) },
    Covered { key: "rt_directional_shadows", rule: most(Region::GROUND, 0.25) },
    Covered { key: "lighting_quality", rule: most(Region::ALL, 0.35) },
    Covered { key: "subsurface_scatter_quality", rule: most(Region::ALL, 0.14) },
    Covered { key: "mirror_quality", rule: most(Region::ALL, 0.30) },
    Covered { key: "tessellation", rule: most(Region::GROUND, 0.18) },
    Covered { key: "pom_quality", rule: most(Region::GROUND, 0.18) },
    Covered { key: "decal_quality", rule: most(Region::GROUND, 0.22) },
    Covered { key: "grass_lod", rule: most(Region::GROUND, 0.35) },
    Covered { key: "lod_scale", rule: most(Region::FAR, 0.30) },
    Covered { key: "imposter_quality", rule: most(Region::FAR, 0.30) },
    Covered { key: "tree_quality", rule: most(Region::ALL, 0.30) },
    Covered { key: "particle_quality", rule: most(Region::ALL, 0.30) },
    Covered { key: "volumetrics_quality", rule: most(Region::FAR, 0.40) },
    Covered { key: "volumetrics_lighting_quality", rule: most(Region::FAR, 0.40) },
    Covered { key: "water_quality", rule: most(Region::ALL, 0.35) },
    Covered { key: "water_lighting_quality", rule: most(Region::ALL, 0.35) },
    Covered { key: "water_reflection_ssr", rule: most(Region::ALL, 0.35) },
    Covered { key: "timecycle_quality", rule: most(Region::ALL, 0.40) },
    // Edges and fine detail: a small square, much zoomed.
    Covered { key: "taa", rule: most(Region::ALL, 0.10) },
    Covered { key: "upscaler_sharpening", rule: most(Region::ALL, 0.10) },
    Covered { key: "sharpen_intensity", rule: most(Region::ALL, 0.10) },
    // The whole picture changes: a big square in the middle.
    Covered { key: "exposure", rule: Rule::Fixed { region: Region::ALL, side: 0.45 } },
    Covered { key: "gamma", rule: Rule::Fixed { region: Region::ALL, side: 0.45 } },
];

/// The options that need a restart and have a preview, one run a value
/// (`key=value`), with how their square is placed. (Changed while this engine runs, the global light
/// leaves lights that move.)
pub const RESTART: &[(&str, Rule)] = &[
    ("host_rt", most(Region::ALL, 0.30)),
    ("reflection_quality", most(Region::ALL, 0.30)),
    ("global_illumination_quality", most(Region::ALL, 0.35)),
    ("rt_local_shadows", most(Region::ALL, 0.25)),
];

/// The picture's modes the launcher offers (`upscaler_mode`'s texts), for
/// the item `image_mode`, each with DLSS and with FSR; Nativo is the
/// title's own TAA (no upscaler) at native.
const IMAGE_MODES: &[&str] = &["native", "quality", "balanced", "performance", "ultra performance"];

/// One photo of an item: its name, and the options set for it (key and
/// choice, by place).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub name: String,
    pub sets: Vec<(&'static str, usize)>,
}

/// An item: the photos of an option's values (or of a few options'
/// together), one square cut out of them all.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub name: String,
    /// The launcher's option it is of.
    pub key: &'static str,
    pub rule: Rule,
    pub frames: Vec<Frame>,
}

fn setting(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.key == key)
}

fn choice(key: &str, text: &str) -> Option<usize> {
    setting(key)?.choices.iter().position(|c| c.text == text)
}

/// The places of `n` values photographed: all, or [`MOST_VALUES`] spread
/// evenly, the first and the last kept.
pub fn thinned(n: usize) -> Vec<usize> {
    if n <= MOST_VALUES {
        return (0..n).collect();
    }
    let mut at: Vec<usize> = (0..MOST_VALUES).map(|i| (i * (n - 1) + (MOST_VALUES - 1) / 2) / (MOST_VALUES - 1)).collect();
    at.dedup();
    at
}

/// The launcher's ray tracing (`host_rt`: off, on), which is `ray_tracing` here.
fn rays(rule: Rule) -> Option<Item> {
    let frames = [("off", "off"), ("on", "hardware")]
        .into_iter()
        .map(|(name, own)| Some(Frame { name: name.into(), sets: vec![("ray_tracing", choice("ray_tracing", own)?)] }))
        .collect::<Option<_>>()?;
    Some(Item { name: "host_rt".into(), key: "host_rt", rule, frames })
}

/// The item of one option: each of its values (thinned) a photo.
fn simple(key: &'static str, rule: Rule) -> Option<Item> {
    let def = setting(key)?;
    let frames = thinned(def.choices.len()).into_iter().map(|i| Frame { name: def.choices[i].text.to_owned(), sets: vec![(key, i)] }).collect();
    Some(Item { name: key.to_owned(), key, rule, frames })
}

/// Every item a run with `todas` photographs: the picture's mode (Nativo,
/// DLAA and each DLSS and FSR mode), the upscaler, then [`COVERED`].
pub fn items() -> Vec<Item> {
    let mut all = Vec::new();
    if let (Some(off), Some(dlss), Some(fsr)) = (choice("upscaler", "off"), choice("upscaler", "dlss"), choice("upscaler", "fsr")) {
        let mut frames = Vec::new();
        if let Some(native) = choice("upscaler_mode", "native") {
            frames.push(Frame { name: "off:native".into(), sets: vec![("upscaler", off), ("upscaler_mode", native)] });
        }
        for (name, up) in [("dlss", dlss), ("fsr", fsr)] {
            for mode in IMAGE_MODES {
                if let Some(m) = choice("upscaler_mode", mode) {
                    frames.push(Frame { name: format!("{name}:{mode}"), sets: vec![("upscaler", up), ("upscaler_mode", m)] });
                }
            }
        }
        all.push(Item { name: "image_mode".into(), key: "upscaler_mode", rule: most(Region::ALL, 0.10), frames });
        if let Some(quality) = choice("upscaler_mode", "quality") {
            let frames = [("off", off), ("dlss", dlss), ("fsr", fsr)]
                .into_iter()
                .map(|(name, up)| Frame { name: name.into(), sets: vec![("upscaler_mode", quality), ("upscaler", up)] })
                .collect();
            all.push(Item { name: "upscaler".into(), key: "upscaler", rule: most(Region::ALL, 0.10), frames });
        }
    }
    all.extend(COVERED.iter().filter_map(|c| simple(c.key, c.rule)));
    all
}

/// What a run is asked to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Asked {
    /// An item: its values one after another.
    Item(Item),
    /// One value of an option that needs a restart, the run's own: its
    /// photo, then the item's square from the values photographed so far.
    Restart { item: Item, frame: usize },
}

/// What `text` asks for, and what it names that is not understood.
pub fn parse(text: &str) -> (Vec<Asked>, Vec<String>) {
    let every = items();
    let mut asked = Vec::new();
    let mut bad = Vec::new();
    for word in text.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        if word.eq_ignore_ascii_case("todas") || word.eq_ignore_ascii_case("all") {
            asked.extend(every.iter().cloned().map(Asked::Item));
        } else if let Some(item) = every.iter().find(|i| i.name == word) {
            asked.push(Asked::Item(item.clone()));
        } else if let Some((key, value)) = word.split_once('=')
            && let Some(&(key, rule)) = RESTART.iter().find(|(k, _)| *k == key)
            && let Some(item) = if key == "host_rt" { rays(rule) } else { simple(key, rule) }
            && let Some(frame) = item.frames.iter().position(|f| f.name == value)
        {
            asked.push(Asked::Restart { item, frame });
        } else {
            bad.push(word.to_owned());
        }
    }
    (asked, bad)
}

/// A file name of `text`: what Windows takes in a name, each other
/// character `-`; no dot or space at the end.
pub fn file_part(text: &str) -> String {
    let s: String = text.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c }).collect();
    s.trim_end_matches(['.', ' ']).to_owned()
}

/// The files of `item`'s frame `frame`: the square (`.png`) and the whole
/// picture made small (`.jpg`), by name in the folder.
pub fn files_of(item: &str, frame: &str) -> (String, String) {
    let stem = format!("{}={}", file_part(item), file_part(frame));
    (format!("{stem}.png"), format!("{stem}.jpg"))
}

/// The photo as taken, before it is cut, in `raw` (`_bruto` of the folder);
/// `again`: the second photo of the item's first value.
fn raw_of(raw: &Path, item: &str, frame: &str, again: bool) -> PathBuf {
    let (png, _) = files_of(item, frame);
    raw.join(if again { png.replace(".png", "~2.rgb") } else { png.replace(".png", ".rgb") })
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// An item's frame that was not photographed, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Missing {
    pub frame: String,
    pub why: String,
}

/// The `.json` of an item, for the launcher: what it is, how its square was
/// placed and where, and its frames' files (those photographed), in order;
/// those not photographed and why.
pub fn json_of(item: &Item, width: u32, height: u32, crop: &Crop, done: &[&Frame], missing: &[Missing], made_at: u64) -> String {
    let rule = item.rule;
    let frames: Vec<String> = done
        .iter()
        .map(|f| {
            let (square, whole) = files_of(&item.name, &f.name);
            format!("{{\"nome\":{},\"recorte\":{},\"inteira\":{}}}", escaped(&f.name), escaped(&square), escaped(&whole))
        })
        .collect();
    let missing: Vec<String> = missing.iter().map(|m| format!("{{\"nome\":{},\"porque\":{}}}", escaped(&m.frame), escaped(&m.why))).collect();
    format!(
        "{{\"versao\":1,\"item\":{},\"chave\":{},\"regra\":{{\"tipo\":{},\"regiao\":{},\"lado\":{:.3}}},\"largura\":{width},\"altura\":{height},\
         \"recorte\":{{\"x\":{},\"y\":{},\"lado\":{},\"forca\":{:.2},\"ruido\":{:.2},\"visivel\":{}}},\"quadros\":[{}],\"faltam\":[{}],\"feito_unix\":{made_at}}}",
        escaped(&item.name),
        escaped(item.key),
        escaped(if rule.fixed() { "fixo" } else { "maior_diferenca" }),
        escaped(rule.region().name()),
        rule.side(),
        crop.x,
        crop.y,
        crop.side,
        crop.strength,
        crop.noise,
        crop.visible,
        frames.join(","),
        missing.join(","),
    )
}

/// How long to wait after setting `key`, which takes effect as `applies`
/// says, for the picture to settle; `base` is the wait of one that takes
/// effect at once.
pub fn settle(key: &str, applies: Applies, base: Duration) -> Duration {
    let mut wait = base;
    if applies == Applies::Reset {
        wait += Duration::from_millis(2500);
    }
    if STREAMING.iter().any(|s| key.contains(s)) {
        wait += Duration::from_millis(3000);
    }
    wait
}

fn seconds(var: &str, default: u64) -> u64 {
    std::env::var(var).ok().and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

/// Where the previews go: `LARP_PREVIEW_CAPTURE_DIR`, else
/// `%LOCALAPPDATA%\FAVELA\previas`.
pub fn folder() -> Option<PathBuf> {
    std::env::var_os("LARP_PREVIEW_CAPTURE_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("FAVELA").join("previas")))
}

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Whether this run is one for the previews.
pub(crate) fn asked() -> bool {
    std::env::var("LARP_PREVIEW_CAPTURE").is_ok_and(|t| !t.trim().is_empty())
}

static STARTED: AtomicBool = AtomicBool::new(false);

/// The run, on a thread of its own, if `LARP_PREVIEW_CAPTURE` is set: called
/// once the settings are read (`crate::settings::load`).
pub fn start() {
    let Some(text) = std::env::var("LARP_PREVIEW_CAPTURE").ok().filter(|t| !t.trim().is_empty()) else { return };
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let (asked, bad) = parse(&text);
    let Some(dir) = folder() else {
        tracing::info!("preview: capture asked, but there is no folder for it (LARP_PREVIEW_CAPTURE_DIR, LOCALAPPDATA)");
        return;
    };
    let photos: usize = asked.iter().map(|a| if let Asked::Item(i) = a { i.frames.len() + 1 } else { 2 }).sum();
    tracing::info!(
        "preview: capture: {} item(s), {photos} photo(s), into {}{}",
        asked.len(),
        dir.display(),
        if bad.is_empty() { String::new() } else { format!("; not understood: {}", bad.join(", ")) }
    );
    if !crate::scene::ferramenta::ticks() {
        tracing::warn!("preview: without the title's script tick its idle camera cannot be sent away");
    }
    motor::keep_idle_camera_away();
    let _ = std::thread::Builder::new().name("larp-preview".into()).spawn(move || run(asked, dir));
}

/// The options set and their picks before, to put back.
struct Kept(Vec<(&'static str, Option<usize>)>);

/// What is chosen of an option, and what runs.
fn standing(key: &str) -> Option<(Option<usize>, Option<usize>)> {
    settings::shown().iter().find(|s| s.def.key == key).map(|s| (s.pick, s.running))
}

impl Kept {
    fn keep(&mut self, key: &'static str) {
        if !self.0.iter().any(|(k, _)| *k == key)
            && let Some((pick, _)) = standing(key)
        {
            self.0.push((key, pick));
        }
    }

    fn put_back(&mut self) {
        for (key, pick) in self.0.drain(..).rev() {
            if let Err(e) = settings::try_pick(key, pick) {
                tracing::warn!("preview: {key} not put back ({e})");
            }
        }
    }
}

/// How a change takes effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    Now,
    /// By the engine's frame reset.
    Reset,
}

/// Sets `key` to choice `to`, as the menu tries it: how it takes effect, or why not.
fn set(key: &'static str, to: usize) -> Result<Applies, String> {
    let applies = match setting(key).map(settings::when_of) {
        None | Some(When::Start(_)) => return Err("needs a restart in this run".into()),
        Some(When::Reset) => Applies::Reset,
        Some(_) => Applies::Now,
    };
    settings::try_pick(key, Some(to)).map(|()| applies)
}

/// Waits until the game is in play, `secs` seconds without a break.
fn in_play_for(secs: u64) {
    let mut since = None;
    loop {
        std::thread::sleep(Duration::from_millis(500));
        if motor::playing() {
            if since.get_or_insert_with(Instant::now).elapsed().as_secs() >= secs {
                return;
            }
        } else {
            since = None;
        }
    }
}

/// The game is in play (waits up to 60 s for it) and the camera is the player's own: whether a photo
/// may be taken now. The idle camera, if it came since that was last asked, is gone again.
fn camera_still() -> bool {
    let start = Instant::now();
    while !motor::playing() {
        if start.elapsed() > Duration::from_secs(60) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    !crate::scene::ferramenta::idle_seen()
}

/// Takes a photo into `path` and waits for it: whether it was written.
fn shoot(path: &Path) -> bool {
    let _ = std::fs::remove_file(path);
    let (given, takes) = std::sync::mpsc::channel();
    crate::render::pictures::want_texels(move |picture| {
        let _ = given.send(picture);
    });
    match takes.recv_timeout(PHOTO_WAIT) {
        Ok(Ok((size, rgb))) => write_raw(path, size, &rgb).inspect_err(|e| tracing::warn!("preview: {}: {e}", path.display())).is_ok(),
        Ok(Err(why)) => {
            tracing::warn!("preview: no picture: {why}");
            false
        }
        Err(_) => false,
    }
}

/// A photo as taken: its width and height, then its pixels (red, green, blue).
fn write_raw(path: &Path, [width, height]: [u32; 2], rgb: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut file = std::fs::File::create(path)?;
    file.write_all(&width.to_le_bytes())?;
    file.write_all(&height.to_le_bytes())?;
    file.write_all(rgb)
}

fn read_raw(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    let mut all = std::fs::read(path).ok()?;
    let word = |at: usize| Some(u32::from_le_bytes(all.get(at..at + 4)?.try_into().ok()?));
    let (width, height) = (word(0)?, word(4)?);
    all.drain(..8);
    (all.len() == width as usize * height as usize * 3 && !all.is_empty()).then_some((all, width, height))
}

fn calm(kept: &mut Kept) {
    if std::env::var("LARP_PREVIEW_CAPTURE_CALMA").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    for (key, value) in [("traffic_density", "0%"), ("crowd_density", "0%"), ("overlay_mode", "off")] {
        if let Some(to) = choice(key, value) {
            kept.keep(key);
            if let Err(why) = set(key, to) {
                tracing::info!("preview: {key} left as it is ({why})");
            }
        }
    }
}

fn run(asked: Vec<Asked>, dir: PathBuf) {
    let wait = seconds("LARP_PREVIEW_CAPTURE_ESPERA", 40);
    let base = Duration::from_millis(seconds("LARP_PREVIEW_CAPTURE_PASSO_MS", 2000));
    let raw = dir.join("_bruto");
    if let Err(e) = std::fs::create_dir_all(&raw) {
        tracing::info!("preview: capture: no folder {} ({e})", raw.display());
        return;
    }
    let _ = std::fs::write(dir.join("previas.json"), format!("{{\"versao\":1,\"pronto\":false,\"comecou_unix\":{}}}", now_unix()));
    in_play_for(wait);
    tracing::info!("preview: capture: in the world for {wait} s; begins");
    let mut calmed = Kept(Vec::new());
    calm(&mut calmed);
    std::thread::sleep(Duration::from_secs(4));
    let (mut made, mut failed) = (Vec::new(), Vec::new());
    for a in &asked {
        let name = match a {
            Asked::Item(i) | Asked::Restart { item: i, .. } => i.name.clone(),
        };
        let ok = match a {
            Asked::Item(item) => take_item(item, &raw, &dir, base),
            Asked::Restart { item, frame } => take_restart(item, *frame, &raw, &dir),
        };
        if ok { made.push(name) } else { failed.push(name) }
    }
    calmed.put_back();
    let list = |v: &[String]| v.iter().map(|s| escaped(s)).collect::<Vec<_>>().join(",");
    let _ = std::fs::write(
        dir.join("previas.json"),
        format!("{{\"versao\":1,\"pronto\":true,\"feito_unix\":{},\"feitos\":[{}],\"falharam\":[{}]}}", now_unix(), list(&made), list(&failed)),
    );
    tracing::info!("preview: capture: done; {} item(s) made, {} not: {}", made.len(), failed.len(), failed.join(", "));
}

/// Photographs every frame of `item` (and its first again, last), then cuts
/// its squares: whether it was made.
fn take_item(item: &Item, raw: &Path, dir: &Path, base: Duration) -> bool {
    for attempt in 0..=AGAIN {
        let _ = crate::scene::ferramenta::idle_seen();
        let mut kept = Kept(Vec::new());
        let mut missing = Vec::new();
        let mut moved = false;
        let mut done = Vec::new();
        for frame in &item.frames {
            let mut applies = Applies::Now;
            let mut refused = None;
            for &(key, to) in &frame.sets {
                kept.keep(key);
                match set(key, to) {
                    Ok(Applies::Reset) => applies = Applies::Reset,
                    Ok(_) => {}
                    Err(why) => refused = Some(format!("{key}: {why}")),
                }
            }
            if let Some(why) = refused {
                tracing::info!("preview: {} {}: not taken ({why})", item.name, frame.name);
                missing.push(Missing { frame: frame.name.clone(), why });
                continue;
            }
            let key = frame.sets.last().map_or("", |(k, _)| *k);
            std::thread::sleep(settle(key, applies, base));
            if !camera_still() {
                moved = true;
                break;
            }
            if shoot(&raw_of(raw, &item.name, &frame.name, false)) {
                done.push(frame);
            } else {
                missing.push(Missing { frame: frame.name.clone(), why: "the photo was not written".into() });
            }
        }
        // The first value again, last: what moved by itself meanwhile.
        if !moved && let Some(first) = done.first() {
            for &(key, to) in &first.sets {
                let _ = set(key, to);
            }
            std::thread::sleep(settle(first.sets.last().map_or("", |(k, _)| *k), Applies::Reset, base));
            moved = !camera_still() || !shoot(&raw_of(raw, &item.name, &first.name, true));
        }
        kept.put_back();
        if moved {
            tracing::info!("preview: {}: the camera moved (or the game left play) while it was taken; again ({}/{AGAIN})", item.name, attempt + 1);
            std::thread::sleep(base);
            continue;
        }
        let made = finish(item, &done, &missing, raw, dir, true);
        tracing::info!("preview: {}: {} of {} photo(s){}", item.name, done.len(), item.frames.len(), if made { "" } else { "; NOT made" });
        return made;
    }
    false
}

/// The run's one value of an option that needs a restart: its photo (and a
/// second, for what moves), then the item's squares from every value
/// photographed so far by the runs before.
fn take_restart(item: &Item, frame: usize, raw: &Path, dir: &Path) -> bool {
    let f = &item.frames[frame];
    // The value the run has: what the run was started with.
    if standing(f.sets[0].0).and_then(|(_, running)| running) != Some(f.sets[0].1) {
        tracing::info!("preview: {} {}: the run does not have that value; started with it in the settings file?", item.name, f.name);
        return false;
    }
    let _ = crate::scene::ferramenta::idle_seen();
    if !camera_still() || !shoot(&raw_of(raw, &item.name, &f.name, false)) {
        return false;
    }
    std::thread::sleep(Duration::from_millis(2500));
    let _ = camera_still() && shoot(&raw_of(raw, &item.name, &f.name, true));
    let done: Vec<&Frame> = item.frames.iter().filter(|f| raw_of(raw, &item.name, &f.name, false).exists()).collect();
    let missing: Vec<Missing> = item
        .frames
        .iter()
        .filter(|f| !done.contains(f))
        .map(|f| Missing { frame: f.name.clone(), why: "needs a restart: another run takes it".into() })
        .collect();
    finish(item, &done, &missing, raw, dir, false)
}

/// Cuts the square of `item` out of its photos in `raw` (`done`, in order;
/// the first one's second photo beside it, if there), writes each square,
/// each whole picture made small and the item's `.json`; the photos as
/// taken are removed if `remove`. Whether it was made.
fn finish(item: &Item, done: &[&Frame], missing: &[Missing], raw: &Path, dir: &Path, remove: bool) -> bool {
    let Some(first) = done.first() else { return false };
    let mut maps: Vec<Luma> = Vec::new();
    let mut size = None;
    for f in done {
        let Some((rgb, w, h)) = read_raw(&raw_of(raw, &item.name, &f.name, false)) else {
            tracing::info!("preview: {} {}: its photo could not be read", item.name, f.name);
            return false;
        };
        if *size.get_or_insert((w, h)) != (w, h) {
            tracing::info!("preview: {}: photos of different sizes", item.name);
            return false;
        }
        maps.push(preview::luma(&rgb, w, h));
    }
    let (width, height) = size.unwrap_or((0, 0));
    let again = read_raw(&raw_of(raw, &item.name, &first.name, true)).filter(|(_, w, h)| (*w, *h) == (width, height)).map(|(rgb, w, h)| preview::luma(&rgb, w, h));
    let Some(crop) = preview::crop(&maps, again.as_ref().map(|a| (&maps[0], a)), width, height, item.rule) else { return false };
    for f in done {
        let path = raw_of(raw, &item.name, &f.name, false);
        let Some((rgb, w, h)) = read_raw(&path) else { return false };
        let (square, whole) = files_of(&item.name, &f.name);
        let cut = preview::cut(&rgb, w, &crop);
        let (small, sw, sh) = preview::shrink(&rgb, w, h, WHOLE_WIDTH);
        let wrote = std::fs::write(dir.join(&square), crate::render::pictures::png([crop.side; 2], &cut))
            .and_then(|()| std::fs::write(dir.join(&whole), super::jpeg::encode(&small, sw, sh, 88)));
        if let Err(e) = wrote {
            tracing::info!("preview: {}: not written ({e})", item.name);
            return false;
        }
    }
    let json = json_of(item, width, height, &crop, done, missing, now_unix());
    if let Err(e) = std::fs::write(dir.join(format!("{}.json", file_part(&item.name))), json) {
        tracing::info!("preview: {}: its .json not written ({e})", item.name);
        return false;
    }
    if remove {
        for f in done {
            let _ = std::fs::remove_file(raw_of(raw, &item.name, &f.name, false));
        }
        let _ = std::fs::remove_file(raw_of(raw, &item.name, &first.name, true));
    }
    tracing::info!(
        item = %item.name,
        x = crop.x,
        y = crop.y,
        side = crop.side,
        strength = crop.strength,
        noise = crop.noise,
        visible = crop.visible,
        "preview capture: the item's square"
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_names_options_there_are_and_takes_hold_without_a_restart() {
        let all = items();
        assert!(all.len() >= COVERED.len() + 2);
        let mut names = std::collections::HashSet::new();
        for item in &all {
            assert!(names.insert(item.name.clone()), "{} twice", item.name);
            assert!(setting(item.key).is_some(), "{}", item.key);
            assert!(!item.frames.is_empty() && item.frames.len() <= 11, "{}", item.name);
            for f in &item.frames {
                for &(key, at) in &f.sets {
                    let def = setting(key).unwrap_or_else(|| panic!("{key}"));
                    assert!(at < def.choices.len());
                    // Each is set while the game runs (the F10 menu's way), not at a start.
                    assert!(!matches!(settings::when_of(def), When::Start(_)), "{key} needs a restart: one run a value");
                }
            }
            // Each frame its own files.
            let files: std::collections::HashSet<_> = item.frames.iter().map(|f| files_of(&item.name, &f.name)).collect();
            assert_eq!(files.len(), item.frames.len(), "{}", item.name);
        }
        for (key, _) in RESTART {
            let own = if *key == "host_rt" { "ray_tracing" } else { key };
            assert!(matches!(settings::when_of(setting(own).unwrap()), When::Start(_)), "{key}");
        }
    }

    #[test]
    fn the_picture_modes_are_nativo_dlaa_and_each_mode_of_dlss_and_fsr() {
        let all = items();
        let modes = all.iter().find(|i| i.name == "image_mode").unwrap();
        let names: Vec<&str> = modes.frames.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names[0], "off:native");
        assert!(names.contains(&"dlss:native") && names.contains(&"dlss:quality") && names.contains(&"fsr:ultra performance"));
        assert_eq!(names.len(), 1 + 2 * IMAGE_MODES.len());
        // The upscaler set before the mode, so that the mode is the upscaler's own.
        assert_eq!(modes.frames[1].sets[0].0, "upscaler");
        let shadows = all.iter().find(|i| i.name == "directional_shadow_quality").unwrap();
        assert_eq!(shadows.frames.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["low", "medium", "high", "ultra"]);
        assert_eq!(shadows.rule.region(), Region::GROUND);
    }

    /// (A key that is not of this engine would be left out without a word.)
    #[test]
    fn every_option_of_the_list_is_there() {
        assert_eq!(items().len(), COVERED.len() + 2);
        let photos: usize = items().iter().map(|i| i.frames.len() + 1).sum();
        println!("photos of a run with `todas`: {photos}");
        assert!((120..=200).contains(&photos), "{photos}: the launcher says how long they take");
        for (key, value) in [("traffic_density", "0%"), ("crowd_density", "0%")] {
            assert!(choice(key, value).is_some(), "{key}");
        }
    }

    #[test]
    fn a_photo_is_kept_as_it_was() {
        let path = std::env::temp_dir().join(format!("favela-previa-{}.rgb", std::process::id()));
        write_raw(&path, [2, 1], &[1, 2, 3, 4, 5, 6]).unwrap();
        assert_eq!(read_raw(&path), Some((vec![1, 2, 3, 4, 5, 6], 2, 1)));
        std::fs::write(&path, [1, 0, 0]).unwrap();
        assert_eq!(read_raw(&path), None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn many_values_are_thinned_evenly_keeping_the_ends() {
        assert_eq!(thinned(4), [0, 1, 2, 3]);
        assert_eq!(thinned(7), (0..7).collect::<Vec<_>>());
        let t = thinned(11);
        assert_eq!(t.len(), 7);
        assert_eq!((t[0], t[6]), (0, 10));
        assert!(t.windows(2).all(|w| w[0] < w[1]));
        let g = thinned(31);
        assert_eq!((g.len(), g[0], *g.last().unwrap()), (7, 0, 30));
    }

    #[test]
    fn a_list_is_read_as_written() {
        let (asked, bad) = parse(" texture_quality , host_rt=on, image_mode, host_rt=sideways, nothing ");
        assert_eq!(bad, ["host_rt=sideways", "nothing"]);
        assert!(matches!(&asked[0], Asked::Item(i) if i.name == "texture_quality"));
        assert!(matches!(&asked[1], Asked::Restart { item, frame } if item.key == "host_rt" && item.frames[*frame].name == "on" && item.frames[*frame].sets[0].0 == "ray_tracing"));
        assert!(matches!(&asked[2], Asked::Item(i) if i.name == "image_mode"));
        let (every, none) = parse("todas");
        assert!(none.is_empty());
        assert_eq!(every.len(), items().len());
    }

    #[test]
    fn file_names_are_ones_windows_takes() {
        assert_eq!(files_of("scaling_mode", "1/2"), ("scaling_mode=1-2.png".into(), "scaling_mode=1-2.jpg".into()));
        assert_eq!(files_of("image_mode", "dlss:ultra performance").0, "image_mode=dlss-ultra performance.png");
        assert_eq!(file_part("a?b. "), "a-b");
        assert_eq!(raw_of(Path::new("x"), "taa", "0", true), Path::new("x").join("taa=0~2.rgb"));
    }

    #[test]
    fn the_json_names_the_square_and_the_files() {
        let item = simple("texture_quality", most(Region::GROUND, 0.16)).unwrap();
        let crop = Crop { x: 10, y: 20, side: 845, strength: 12.5, noise: 0.25, visible: true };
        let done: Vec<&Frame> = item.frames.iter().take(2).collect();
        let missing = [Missing { frame: "high".into(), why: "a \"why\"".into() }];
        let json = json_of(&item, 3840, 2160, &crop, &done, &missing, 7);
        assert!(json.starts_with("{\"versao\":1,\"item\":\"texture_quality\",\"chave\":\"texture_quality\""), "{json}");
        assert!(json.contains("\"regra\":{\"tipo\":\"maior_diferenca\",\"regiao\":\"chao\",\"lado\":0.160}"), "{json}");
        assert!(json.contains("\"recorte\":{\"x\":10,\"y\":20,\"lado\":845,\"forca\":12.50,\"ruido\":0.25,\"visivel\":true}"), "{json}");
        assert!(json.contains("{\"nome\":\"low\",\"recorte\":\"texture_quality=low.png\",\"inteira\":\"texture_quality=low.jpg\"}"), "{json}");
        assert!(json.contains("\"faltam\":[{\"nome\":\"high\",\"porque\":\"a \\\"why\\\"\"}]"), "{json}");
        assert!(json.ends_with("\"feito_unix\":7}"));
    }

    #[test]
    fn streaming_options_and_frame_resets_wait_longer() {
        let base = Duration::from_millis(2000);
        assert_eq!(settle("gamma", Applies::Now, base), base);
        assert_eq!(settle("taa", Applies::Reset, base), Duration::from_millis(4500));
        assert_eq!(settle("texture_quality", Applies::Now, base), Duration::from_millis(5000));
        assert_eq!(settle("grass_lod", Applies::Reset, base), Duration::from_millis(7500));
    }
}
