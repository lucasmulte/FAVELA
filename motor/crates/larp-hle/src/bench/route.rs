//! The benchmark's route file (`LARP_BENCH_ROUTE`): JSON, version 1. What
//! each scene asks for (clock, weather, rain, density, the radar, the
//! camera's path), read and checked before the title is in the world, and
//! the camera's pose at any moment of a scene ([`pose_at`]). Pure: no title,
//! no clock; tested below.
//!
//! ```json
//! {"versao": 1, "rota": "camera-rapido", "revisao": "2026-12-14a",
//!  "nome": "Rota de câmera — Rápido (2 min)", "total_s": 120, "meta_fps": 30,
//!  "inicio_esperado": {"pos": [-5356.1, 3484.4, 66.6], "tolerancia_m": 5},
//!  "espera_mundo_s": 45,
//!  "cenas": [{"id": "centro", "nome": "Centro (câmera)", "duracao_s": 40,
//!    "assentar_s": 20, "assentar_max_s": 90,
//!    "relogio": {"hora": 13, "minuto": 0}, "clima": "sunny", "chuva": null,
//!    "densidade": {"veiculos": null, "pessoas": null}, "radar": null,
//!    "camera": {"fov": 60, "altura_min": 55, "foco": "camera",
//!      "chaves": [{"t": 0, "pos": [-230, -640], "altura": 50, "rumo": 315, "inclinacao": -12},
//!                 {"t": 40, "pos": [-230, 560], "altura": 50, "rumo": 315, "inclinacao": -12}]}}]}
//! ```
//!
//! A key's `pos` is `[x, y]` with `altura` metres above the title's height
//! map there (resolved in the title, [`resolve`]), or `[x, y, z]` with `z`
//! absolute. `rumo` is the heading in degrees as the title has it (0 north,
//! +Y; 90 west, -X); `inclinacao` the pitch in degrees (negative: down).
//! The camera moves by the wall clock from the scene's start: the same path
//! in the same time on any PC (a slow PC draws fewer frames of it).
//!
//! An anchored scene (FAVELA 19/12) holds the player, and by default a still
//! camera, at one place ([`super::anchor`]):
//!
//! ```json
//! {"id": "motel_exterior", "duracao_s": 30, "assentar_s": 45, "assentar_max_s": 180, "capturas": 2,
//!  "relogio": {"hora": 13}, "clima": "sunny", "densidade": {"veiculos": 0, "pessoas": 0},
//!  "desenhos_esperados": [5500, 7500],
//!  "ancora": {"jogador": [-5336.1, 3495.8, 66.7], "rumo": 119, "tolerancia_m": 0.5,
//!             "local": "exterior", "mostrar_jogador": false},
//!  "camera": {"fov": 60, "fixa": {"pos": [-5336.1, 3495.8, 67.4], "rumo": 119, "inclinacao": 0}}}
//! ```
//!
//! Without `camera` an anchored scene looks from the player's eyes, the way
//! it faces. `capturas`: pictures taken after the measured seconds, the
//! camera held. `desenhos_esperados`: the least and most the median of draws
//! per frame may be. The route's `"vista": "jogo"`: no script camera in any
//! scene (each needs an anchor): the gameplay camera, as it stands behind the
//! held player.

use larp_gpu::achievements::json::{self, Value};

use super::anchor::{Anchor, Place};

/// The most scenes a route has.
const MOST_SCENES: usize = 32;
/// The most pictures a scene takes.
const MOST_CAPTURES: f64 = 20.0;
/// The eyes of a standing player over its place.
const EYES_OVER_PLACE: f32 = 0.7;
/// The farthest coordinate taken (the map is some 16 km across).
const FARTHEST: f32 = 20_000.0;
/// Where the height map is read along a path to keep the camera above it.
const SAMPLE_EVERY_M: f32 = 10.0;

/// A route.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub id: String,
    pub revision: String,
    pub name: String,
    /// The frame rate the share of frames "within the target" is counted
    /// against (`LARP_BENCH_META_FPS` overrides it).
    pub target_fps: Option<f64>,
    /// Where the save puts the player, and how far off it may be.
    pub start: Option<([f32; 3], f32)>,
    /// How long the player is in the world, without a break, before the
    /// first scene.
    pub world_wait_s: f64,
    /// `"vista": "jogo"`: the gameplay camera behind the anchored player, no script camera.
    pub game_view: bool,
    pub scenes: Vec<Scene>,
}

/// A scene.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub id: String,
    pub name: String,
    /// The name in English (`nome_en`), else `name`.
    pub name_en: String,
    pub duration_s: f64,
    /// At least this long between the camera's cut and the measuring, and
    /// at most `settle_max_s` (then the scene is not measured).
    pub settle_s: f64,
    pub settle_max_s: f64,
    /// Hour and minute held, if any.
    pub clock: Option<(u32, u32)>,
    /// The weather held: its place, as [`crate::mods::weather_place`] tells it.
    pub weather: Option<usize>,
    /// Rain intensity (0..1) asked of the title each frame, if any.
    pub rain: Option<f32>,
    pub density: Density,
    /// The radar shown (true) or hidden (false); none: as the game has it.
    pub radar: Option<bool>,
    pub camera: Camera,
    /// Which of the scores it is in (`mede`): `geral`, `placa` or `cpu`.
    pub gauges: &'static str,
    /// What this scene stands in for (the full route's interior: a street).
    pub replaces: Option<String>,
    /// Where the player is held through the scene.
    pub anchor: Option<Anchor>,
    /// Pictures taken once the scene is measured.
    pub captures: u32,
    /// The least and most the median of draws per frame may be.
    pub draws: Option<(u32, u32)>,
}

/// Density multipliers asked of the title each frame (none: its own).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Density {
    pub vehicles: Option<f32>,
    pub random_vehicles: Option<f32>,
    pub parked: Option<f32>,
    pub peds: Option<f32>,
    pub scenario_peds: Option<f32>,
}

impl Density {
    pub fn any(&self) -> bool {
        self.vehicles.is_some()
            || self.random_vehicles.is_some()
            || self.parked.is_some()
            || self.peds.is_some()
            || self.scenario_peds.is_some()
    }
}

/// What the world streams around.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The camera (`SET_FOCUS_POS_AND_VEL` each tick).
    Camera,
    /// The camera, and the hidden player is moved under it too (the
    /// population and collision follow the player).
    CameraAndPlayer,
}

/// A key's height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Height {
    /// Metres above the height map.
    Above(f32),
    /// Absolute.
    At(f32),
}

/// A key of the camera's path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub t: f64,
    pub x: f32,
    pub y: f32,
    pub height: Height,
    pub heading: f32,
    pub pitch: f32,
    pub fov: Option<f32>,
}

/// The camera's path in a scene.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub fov: f32,
    /// The lowest the camera goes (absolute), if any.
    pub z_min: Option<f32>,
    pub focus: Focus,
    pub keys: Vec<Key>,
}

/// A key with its height resolved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resolved {
    pub t: f64,
    pub pos: [f32; 3],
    pub heading: f32,
    pub pitch: f32,
    pub fov: f32,
}

/// Where the camera is and looks at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub pos: [f32; 3],
    /// Pitch, roll and heading, in degrees (the title's order 2 takes them so).
    pub rot_deg: [f32; 3],
    pub fov: f32,
    /// Metres per second (for the streaming's focus).
    pub vel: [f32; 3],
}

impl Route {
    /// The route's length in seconds (what is measured).
    pub fn total_s(&self) -> f64 {
        self.scenes.iter().map(|s| s.duration_s).sum()
    }
}

fn number(v: &Value, key: &str, at: &str) -> Result<f64, String> {
    v.get(key)
        .and_then(|n| match n {
            Value::Num(n) => Some(*n),
            _ => None,
        })
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{at}.{key}: a number is needed"))
}

fn number_or(v: &Value, key: &str, at: &str, default: f64) -> Result<f64, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(_) => number(v, key, at),
    }
}

/// A number that may be absent or null.
fn maybe(v: &Value, key: &str, at: &str) -> Result<Option<f64>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => number(v, key, at).map(Some),
    }
}

fn text(v: &Value, key: &str, at: &str) -> Result<String, String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned).ok_or_else(|| format!("{at}.{key}: a text is needed"))
}

fn within(n: f64, lo: f64, hi: f64, what: &str) -> Result<f64, String> {
    if (lo..=hi).contains(&n) { Ok(n) } else { Err(format!("{what}: {n} is not within {lo}..{hi}")) }
}

/// The route of `text`, checked; what is wrong, said with where.
pub fn parse(text_in: &str) -> Result<Route, String> {
    let root = json::parse(text_in).ok_or("the route is not JSON")?;
    let version = number(&root, "versao", "rota")?;
    if version != 1.0 {
        return Err(format!("rota.versao: {version} (only 1 is read)"));
    }
    let id = text(&root, "rota", "rota")?;
    let revision = root.get("revisao").and_then(Value::as_str).unwrap_or("").to_owned();
    let name = root.get("nome").and_then(Value::as_str).unwrap_or(&id).to_owned();
    let target_fps = maybe(&root, "meta_fps", "rota")?.map(|f| within(f, 1.0, 1000.0, "rota.meta_fps")).transpose()?;
    let start = match root.get("inicio_esperado") {
        None | Some(Value::Null) => None,
        Some(s) => {
            let pos = vector(s.get("pos"), "rota.inicio_esperado.pos", 3)?;
            let tolerance = within(number_or(s, "tolerancia_m", "rota.inicio_esperado", 5.0)?, 0.1, 1000.0, "rota.inicio_esperado.tolerancia_m")?;
            Some(([pos[0], pos[1], pos[2]], tolerance as f32))
        }
    };
    let world_wait_s = within(number_or(&root, "espera_mundo_s", "rota", 45.0)?, 0.0, 600.0, "rota.espera_mundo_s")?;
    let game_view = match root.get("vista") {
        None | Some(Value::Null) => false,
        Some(Value::Str(v)) if v == "camera" => false,
        Some(Value::Str(v)) if v == "jogo" => true,
        Some(_) => return Err("rota.vista: camera or jogo".into()),
    };
    let Some(Value::Arr(list)) = root.get("cenas") else { return Err("rota.cenas: a list of scenes is needed".into()) };
    if list.is_empty() || list.len() > MOST_SCENES {
        return Err(format!("rota.cenas: {} scene(s) (1 to {MOST_SCENES})", list.len()));
    }
    let mut scenes = Vec::with_capacity(list.len());
    for (i, s) in list.iter().enumerate() {
        let scene = parse_scene(s, &format!("cenas[{i}]"))?;
        if scenes.iter().any(|o: &Scene| o.id == scene.id) {
            return Err(format!("cenas[{i}].id: {} twice", scene.id));
        }
        if game_view && scene.anchor.is_none() {
            return Err(format!("cenas[{i}].ancora: needed with rota.vista jogo"));
        }
        scenes.push(scene);
    }
    let route = Route { id, revision, name, target_fps, start, world_wait_s, game_view, scenes };
    if let Some(total) = maybe(&root, "total_s", "rota")? {
        if (route.total_s() - total).abs() > 0.01 {
            return Err(format!("rota.total_s: {total} s, but the scenes take {} s", route.total_s()));
        }
    }
    Ok(route)
}

/// A list of `n` numbers (2 or 3 when `n` is 0).
fn vector(v: Option<&Value>, at: &str, n: usize) -> Result<Vec<f32>, String> {
    let Some(Value::Arr(items)) = v else { return Err(format!("{at}: a list of numbers is needed")) };
    let fits = if n == 0 { (2..=3).contains(&items.len()) } else { items.len() == n };
    if !fits {
        return Err(format!("{at}: {} number(s)", items.len()));
    }
    items
        .iter()
        .map(|x| match x {
            Value::Num(x) if x.is_finite() && x.abs() <= f64::from(FARTHEST) => Ok(*x as f32),
            _ => Err(format!("{at}: not a coordinate")),
        })
        .collect()
}

fn parse_scene(s: &Value, at: &str) -> Result<Scene, String> {
    let id = text(s, "id", at)?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(format!("{at}.id: letters, digits, - and _ only"));
    }
    let name = s.get("nome").and_then(Value::as_str).unwrap_or(&id).to_owned();
    let name_en = s.get("nome_en").and_then(Value::as_str).unwrap_or(&name).to_owned();
    let duration_s = within(number(s, "duracao_s", at)?, 1.0, 600.0, &format!("{at}.duracao_s"))?;
    let settle_s = within(number_or(s, "assentar_s", at, 20.0)?, 0.0, 600.0, &format!("{at}.assentar_s"))?;
    let settle_max_s = within(number_or(s, "assentar_max_s", at, settle_s.max(20.0) * 4.0)?, settle_s, 1800.0, &format!("{at}.assentar_max_s"))?;
    let clock = match s.get("relogio") {
        None | Some(Value::Null) => None,
        Some(c) => {
            let at = format!("{at}.relogio");
            let hour = within(number(c, "hora", &at)?, 0.0, 23.0, &format!("{at}.hora"))?;
            let minute = within(number_or(c, "minuto", &at, 0.0)?, 0.0, 59.0, &format!("{at}.minuto"))?;
            if hour.fract() != 0.0 || minute.fract() != 0.0 {
                return Err(format!("{at}: whole hours and minutes"));
            }
            Some((hour as u32, minute as u32))
        }
    };
    let weather = match s.get("clima") {
        None | Some(Value::Null) => None,
        Some(Value::Str(w)) => Some(
            crate::mods::weather_place(w)
                .ok_or_else(|| format!("{at}.clima: {w} is not one of the title's weathers"))?,
        ),
        Some(_) => return Err(format!("{at}.clima: a weather's name is needed")),
    };
    let rain = maybe(s, "chuva", at)?.map(|r| within(r, 0.0, 1.0, &format!("{at}.chuva"))).transpose()?.map(|r| r as f32);
    let density = match s.get("densidade") {
        None | Some(Value::Null) => Density::default(),
        Some(d) => {
            let at = format!("{at}.densidade");
            let one = |key: &str| -> Result<Option<f32>, String> {
                maybe(d, key, &at)?.map(|m| within(m, 0.0, 3.0, &format!("{at}.{key}")).map(|m| m as f32)).transpose()
            };
            Density {
                vehicles: one("veiculos")?,
                random_vehicles: one("veiculos_aleatorios")?,
                parked: one("estacionados")?,
                peds: one("pessoas")?,
                scenario_peds: one("pessoas_cenario")?,
            }
        }
    };
    let radar = match s.get("radar") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err(format!("{at}.radar: true, false or null")),
    };
    let gauges = match s.get("mede") {
        None | Some(Value::Null) => "geral",
        Some(Value::Str(w)) => *["geral", "placa", "cpu"].iter().find(|k| *k == w).ok_or_else(|| format!("{at}.mede: geral, placa or cpu"))?,
        Some(_) => return Err(format!("{at}.mede: geral, placa or cpu")),
    };
    let replaces = s.get("substitui").and_then(Value::as_str).map(str::to_owned);
    let anchor = match s.get("ancora") {
        None | Some(Value::Null) => None,
        Some(a) => Some(parse_anchor(a, &format!("{at}.ancora"))?),
    };
    let camera = match (s.get("camera"), &anchor) {
        (None | Some(Value::Null), None) => return Err(format!("{at}.camera: needed")),
        (None | Some(Value::Null), Some(a)) => {
            let [x, y, z] = a.player;
            still_camera(60.0, duration_s, [x, y, z + EYES_OVER_PLACE], a.heading.unwrap_or(0.0), 0.0)
        }
        (Some(c), _) => parse_camera(c, &format!("{at}.camera"), duration_s)?,
    };
    if anchor.is_some() && camera.focus == Focus::CameraAndPlayer {
        return Err(format!("{at}.camera.foco: camera+jogador moves the player the anchor holds"));
    }
    let captures = within(number_or(s, "capturas", at, 0.0)?, 0.0, MOST_CAPTURES, &format!("{at}.capturas"))?;
    if captures.fract() != 0.0 {
        return Err(format!("{at}.capturas: a whole number"));
    }
    let draws = match s.get("desenhos_esperados") {
        None | Some(Value::Null) => None,
        Some(Value::Arr(d)) => match d.as_slice() {
            [Value::Num(lo), Value::Num(hi)] if *lo >= 0.0 && hi >= lo && *hi <= 1e6 => Some((*lo as u32, *hi as u32)),
            _ => return Err(format!("{at}.desenhos_esperados: the least and the most, two numbers")),
        },
        Some(_) => return Err(format!("{at}.desenhos_esperados: the least and the most, two numbers")),
    };
    Ok(Scene {
        id,
        name,
        name_en,
        duration_s,
        settle_s,
        settle_max_s,
        clock,
        weather,
        rain,
        density,
        radar,
        camera,
        gauges,
        replaces,
        anchor,
        captures: captures as u32,
        draws,
    })
}

fn parse_anchor(a: &Value, at: &str) -> Result<Anchor, String> {
    let p = vector(a.get("jogador"), &format!("{at}.jogador"), 3)?;
    let heading = maybe(a, "rumo", at)?.map(|h| h.rem_euclid(360.0) as f32);
    let tolerance_m = within(number_or(a, "tolerancia_m", at, 0.5)?, 0.05, 50.0, &format!("{at}.tolerancia_m"))? as f32;
    let place = match a.get("local") {
        None | Some(Value::Null) => None,
        Some(Value::Str(w)) if w == "interior" => Some(Place::Interior),
        Some(Value::Str(w)) if w == "exterior" => Some(Place::Exterior),
        Some(_) => return Err(format!("{at}.local: interior or exterior")),
    };
    let show = match a.get("mostrar_jogador") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(format!("{at}.mostrar_jogador: true or false")),
    };
    Ok(Anchor { player: [p[0], p[1], p[2]], heading, tolerance_m, place, show })
}

/// A camera that stands still at `pos` through the scene.
fn still_camera(fov: f32, duration_s: f64, pos: [f32; 3], heading: f32, pitch: f32) -> Camera {
    let key = |t: f64| Key { t, x: pos[0], y: pos[1], height: Height::At(pos[2]), heading, pitch, fov: None };
    Camera { fov, z_min: None, focus: Focus::Camera, keys: vec![key(0.0), key(duration_s)] }
}

fn parse_camera(c: &Value, at: &str, duration_s: f64) -> Result<Camera, String> {
    let fov = within(number_or(c, "fov", at, 60.0)?, 1.0, 130.0, &format!("{at}.fov"))? as f32;
    let z_min = maybe(c, "altura_min", at)?.map(|z| within(z, -100.0, 3000.0, &format!("{at}.altura_min"))).transpose()?.map(|z| z as f32);
    let focus = match c.get("foco").and_then(Value::as_str) {
        None | Some("camera") => Focus::Camera,
        Some("camera+jogador") => Focus::CameraAndPlayer,
        Some(other) => return Err(format!("{at}.foco: {other} (camera or camera+jogador)")),
    };
    if let Some(f) = c.get("fixa").filter(|f| !matches!(f, Value::Null)) {
        if c.get("chaves").is_some() {
            return Err(format!("{at}: fixa or chaves, not both"));
        }
        let at = format!("{at}.fixa");
        let p = vector(f.get("pos"), &format!("{at}.pos"), 3)?;
        let heading = number_or(f, "rumo", &at, 0.0)?.rem_euclid(360.0) as f32;
        let pitch = within(number_or(f, "inclinacao", &at, 0.0)?, -89.0, 89.0, &format!("{at}.inclinacao"))? as f32;
        return Ok(Camera { z_min, focus, ..still_camera(fov, duration_s, [p[0], p[1], p[2]], heading, pitch) });
    }
    let Some(Value::Arr(list)) = c.get("chaves") else { return Err(format!("{at}.chaves: a list of keys is needed")) };
    if list.len() < 2 {
        return Err(format!("{at}.chaves: two keys at least"));
    }
    let mut keys: Vec<Key> = Vec::with_capacity(list.len());
    for (i, k) in list.iter().enumerate() {
        let at = format!("{at}.chaves[{i}]");
        let t = within(number(k, "t", &at)?, 0.0, duration_s, &format!("{at}.t"))?;
        if let Some(before) = keys.last()
            && t <= before.t
        {
            return Err(format!("{at}.t: {t} after {} (times go up)", before.t));
        }
        let pos = vector(k.get("pos"), &format!("{at}.pos"), 0)?;
        let height = match pos.get(2) {
            Some(&z) => Height::At(z),
            None => Height::Above(within(number(k, "altura", &at)?, -50.0, 2000.0, &format!("{at}.altura"))? as f32),
        };
        let heading = number_or(k, "rumo", &at, 0.0)?.rem_euclid(360.0) as f32;
        let pitch = within(number_or(k, "inclinacao", &at, 0.0)?, -89.0, 89.0, &format!("{at}.inclinacao"))? as f32;
        let fov = maybe(k, "fov", &at)?.map(|f| within(f, 1.0, 130.0, &format!("{at}.fov"))).transpose()?.map(|f| f as f32);
        keys.push(Key { t, x: pos[0], y: pos[1], height, heading, pitch, fov });
    }
    if keys[0].t != 0.0 {
        return Err(format!("{at}.chaves[0].t: the first key is at 0"));
    }
    let last = keys[keys.len() - 1].t;
    if (last - duration_s).abs() > 1e-6 {
        return Err(format!("{at}.chaves: the last key is at {last}, the scene lasts {duration_s}"));
    }
    Ok(Camera { fov, z_min, focus, keys })
}

/// The keys of `camera` with their heights: a key above the height map
/// takes the highest of (map + its height) along the halves of the
/// segments beside it, read every [`SAMPLE_EVERY_M`] (so the line between
/// two keys does not cut a hill), and never below `z_min`. Where the map
/// says nothing the height counts from 0 (and `z_min` still holds). How
/// many readings found no map.
pub fn resolve(camera: &Camera, ground: &mut dyn FnMut(f32, f32) -> Option<f32>) -> (Vec<Resolved>, usize) {
    let mut blind = 0;
    let keys = &camera.keys;
    let mut out = Vec::with_capacity(keys.len());
    for (i, k) in keys.iter().enumerate() {
        let z = match k.height {
            Height::At(z) => z,
            Height::Above(h) => {
                let mut points = vec![(k.x, k.y)];
                for j in [i.checked_sub(1), Some(i + 1)].into_iter().flatten() {
                    let Some(o) = keys.get(j) else { continue };
                    let (dx, dy) = ((o.x - k.x) * 0.5, (o.y - k.y) * 0.5);
                    let steps = ((dx * dx + dy * dy).sqrt() / SAMPLE_EVERY_M).ceil().max(1.0) as usize;
                    for s in 1..=steps.min(2000) {
                        let f = s as f32 / steps as f32;
                        points.push((k.x + dx * f, k.y + dy * f));
                    }
                }
                let mut top = f32::MIN;
                for (x, y) in points {
                    let g = ground(x, y).unwrap_or_else(|| {
                        blind += 1;
                        0.0
                    });
                    top = top.max(g + h);
                }
                top
            }
        };
        let z = camera.z_min.map_or(z, |m| z.max(m));
        out.push(Resolved { t: k.t, pos: [k.x, k.y, z], heading: k.heading, pitch: k.pitch, fov: k.fov.unwrap_or(camera.fov) });
    }
    (out, blind)
}

/// The shortest turn from `a` to `b` (degrees), in -180..180.
fn turn(a: f32, b: f32) -> f32 {
    (b - a + 540.0).rem_euclid(360.0) - 180.0
}

/// The pose at `t` seconds into the scene (held at the ends): position on
/// a Catmull-Rom curve through the keys (a straight line with two keys),
/// heading by the shortest turn, pitch and field of view straight between
/// keys.
pub fn pose_at(keys: &[Resolved], t: f64) -> Pose {
    let n = keys.len();
    if n == 0 {
        return Pose { pos: [0.0; 3], rot_deg: [0.0; 3], fov: 60.0, vel: [0.0; 3] };
    }
    if n == 1 || t <= keys[0].t {
        let k = keys[0];
        return Pose { pos: k.pos, rot_deg: [k.pitch, 0.0, k.heading], fov: k.fov, vel: [0.0; 3] };
    }
    if t >= keys[n - 1].t {
        let k = keys[n - 1];
        return Pose { pos: k.pos, rot_deg: [k.pitch, 0.0, k.heading], fov: k.fov, vel: [0.0; 3] };
    }
    let i = keys.windows(2).position(|w| t >= w[0].t && t < w[1].t).unwrap_or(n - 2);
    let (a, b) = (keys[i], keys[i + 1]);
    let span = (b.t - a.t).max(1e-6);
    let u = ((t - a.t) / span) as f32;
    let p1 = a.pos;
    let p2 = b.pos;
    let p0 = if i > 0 { keys[i - 1].pos } else { std::array::from_fn(|c| 2.0 * p1[c] - p2[c]) };
    let p3 = if i + 2 < n { keys[i + 2].pos } else { std::array::from_fn(|c| 2.0 * p2[c] - p1[c]) };
    let (u2, u3) = (u * u, u * u * u);
    let pos = std::array::from_fn(|c| {
        0.5 * (2.0 * p1[c]
            + (-p0[c] + p2[c]) * u
            + (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * u2
            + (-p0[c] + 3.0 * p1[c] - 3.0 * p2[c] + p3[c]) * u3)
    });
    let vel = std::array::from_fn(|c| {
        0.5 * ((-p0[c] + p2[c])
            + 2.0 * (2.0 * p0[c] - 5.0 * p1[c] + 4.0 * p2[c] - p3[c]) * u
            + 3.0 * (-p0[c] + 3.0 * p1[c] - 3.0 * p2[c] + p3[c]) * u2)
            / span as f32
    });
    let heading = (a.heading + turn(a.heading, b.heading) * u).rem_euclid(360.0);
    let pitch = a.pitch + (b.pitch - a.pitch) * u;
    let fov = a.fov + (b.fov - a.fov) * u;
    Pose { pos, rot_deg: [pitch, 0.0, heading], fov, vel }
}

/// The heading (degrees, the title's way) of a step `(dx, dy)`.
pub fn heading_of(dx: f32, dy: f32) -> f32 {
    (-dx).atan2(dy).to_degrees().rem_euclid(360.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{"versao": 1, "rota": "teste", "revisao": "r1", "total_s": 50, "meta_fps": 30,
      "inicio_esperado": {"pos": [-5356.1, 3484.4, 66.6], "tolerancia_m": 5},
      "cenas": [
        {"id": "a", "nome": "A", "duracao_s": 40, "assentar_s": 10, "relogio": {"hora": 21, "minuto": 30},
         "clima": "thunderstorm", "chuva": 1.0, "densidade": {"veiculos": 1.0, "pessoas": null}, "radar": false,
         "camera": {"fov": 60, "altura_min": 55, "chaves": [
           {"t": 0, "pos": [0, 0], "altura": 50, "rumo": 0, "inclinacao": -10},
           {"t": 20, "pos": [0, 600], "altura": 50, "rumo": 350},
           {"t": 40, "pos": [0, 1200, 300], "rumo": 10, "fov": 70}]}},
        {"id": "b", "duracao_s": 10, "camera": {"foco": "camera+jogador", "chaves": [
           {"t": 0, "pos": [1, 2, 3]}, {"t": 10, "pos": [4, 5, 6]}]}}]}"#;

    #[test]
    fn a_good_route_is_read_as_written() {
        let r = parse(GOOD).unwrap();
        assert_eq!(r.id, "teste");
        assert_eq!(r.total_s(), 50.0);
        assert_eq!(r.target_fps, Some(30.0));
        assert_eq!(r.start, Some(([-5356.1, 3484.4, 66.6], 5.0)));
        assert_eq!(r.world_wait_s, 45.0);
        let a = &r.scenes[0];
        assert_eq!(a.clock, Some((21, 30)));
        assert_eq!(crate::mods::weather_name(a.weather.unwrap()), "thunderstorm");
        let season = parse(&GOOD.replace("thunderstorm", "estacao:shower")).unwrap();
        assert_eq!(crate::mods::weather_name(season.scenes[0].weather.unwrap()), "estacao:shower");
        assert_eq!(a.rain, Some(1.0));
        assert_eq!(a.density.vehicles, Some(1.0));
        assert_eq!(a.density.peds, None);
        assert!(a.density.any());
        assert_eq!(a.radar, Some(false));
        assert_eq!(a.settle_max_s, 80.0);
        assert_eq!(a.camera.keys.len(), 3);
        assert_eq!(a.camera.keys[0].height, Height::Above(50.0));
        assert_eq!(a.camera.keys[2].height, Height::At(300.0));
        assert_eq!(a.camera.keys[2].fov, Some(70.0));
        let b = &r.scenes[1];
        assert_eq!(b.name, "b");
        assert_eq!(b.weather, None);
        assert!(!b.density.any());
        assert_eq!(b.camera.focus, Focus::CameraAndPlayer);
    }

    #[test]
    fn what_is_wrong_in_a_route_is_said_with_where() {
        let bad = |from: &str, to: &str| parse(&GOOD.replacen(from, to, 1)).unwrap_err();
        assert!(parse("nada").is_err());
        assert!(bad(r#""versao": 1"#, r#""versao": 2"#).contains("versao"));
        assert!(bad(r#""total_s": 50"#, r#""total_s": 120"#).contains("total_s"));
        assert!(bad(r#""clima": "thunderstorm""#, r#""clima": "neve""#).contains("cenas[0].clima"));
        assert!(bad(r#""hora": 21"#, r#""hora": 24"#).contains("relogio.hora"));
        assert!(bad(r#""chuva": 1.0"#, r#""chuva": 2"#).contains("chuva"));
        assert!(bad(r#""id": "b""#, r#""id": "a""#).contains("twice"));
        assert!(bad(r#"{"t": 40, "pos""#, r#"{"t": 39, "pos""#).contains("last key"));
        assert!(bad(r#"{"t": 20, "pos""#, r#"{"t": 0, "pos""#).contains("times go up"));
        assert!(bad(r#""inclinacao": -10"#, r#""inclinacao": -100"#).contains("inclinacao"));
        assert!(bad(r#""fov": 60"#, r#""fov": 200"#).contains("fov"));
        assert!(bad(r#""foco": "camera+jogador""#, r#""foco": "nave""#).contains("foco"));
        assert!(bad(r#"[0, 600]"#, r#"[0]"#).contains("pos"));
        assert!(bad(r#""radar": false"#, r#""radar": 1"#).contains("radar"));
        assert!(bad(r#""duracao_s": 10"#, r#""duracao_s": 0"#).contains("duracao_s"));
    }

    #[test]
    fn heights_follow_the_map_along_the_path_and_never_go_below_the_floor() {
        let r = parse(GOOD).unwrap();
        let cam = &r.scenes[0].camera;
        // A hill of 40 m at y = 250 (between the first two keys), flat 0 elsewhere.
        let mut ground = |_x: f32, y: f32| Some(if (240.0..=260.0).contains(&y) { 40.0 } else { 0.0 });
        let (keys, blind) = resolve(cam, &mut ground);
        assert_eq!(blind, 0);
        assert_eq!(keys[0].pos[2], 90.0, "the hill lies on the first half of the segment");
        assert_eq!(keys[1].pos[2], 55.0, "50 above flat ground, raised to the floor of 55");
        assert_eq!(keys[2].pos[2], 300.0, "an absolute height is kept");
        assert_eq!(keys[1].fov, 60.0);
        let (keys, blind) = resolve(cam, &mut |_, _| None);
        assert!(blind > 0);
        assert_eq!(keys[0].pos[2], 55.0);
    }

    #[test]
    fn the_pose_moves_along_the_keys_by_the_clock() {
        let k = |t: f64, y: f32, heading: f32| Resolved { t, pos: [0.0, y, 10.0], heading, pitch: -10.0, fov: 60.0 };
        // Two keys: a straight line at 30 m/s.
        let two = [k(0.0, 0.0, 350.0), k(40.0, 1200.0, 10.0)];
        let p = pose_at(&two, 20.0);
        assert!((p.pos[1] - 600.0).abs() < 1e-3);
        assert!((p.vel[1] - 30.0).abs() < 1e-3);
        assert!((p.rot_deg[2] - 0.0).abs() < 1e-3 || (p.rot_deg[2] - 360.0).abs() < 1e-3, "350 to 10 turns through north");
        assert_eq!(pose_at(&two, -1.0).pos, two[0].pos);
        assert_eq!(pose_at(&two, 99.0).pos, two[1].pos);
        // Three keys: the curve passes through each.
        let three = [k(0.0, 0.0, 0.0), k(10.0, 100.0, 0.0), k(20.0, 400.0, 0.0)];
        assert!((pose_at(&three, 10.0).pos[1] - 100.0).abs() < 1e-3);
        assert!(pose_at(&three, 5.0).pos[1] > 0.0 && pose_at(&three, 5.0).pos[1] < 100.0);
        assert!((pose_at(&three, 19.999).pos[1] - 400.0).abs() < 1.0);
    }

    #[test]
    fn a_heading_is_the_titles_way() {
        assert!((heading_of(0.0, 1.0) - 0.0).abs() < 1e-3);
        assert!((heading_of(-1.0, 0.0) - 90.0).abs() < 1e-3);
        assert!((heading_of(0.0, -1.0) - 180.0).abs() < 1e-3);
        assert!((heading_of(1.0, 0.0) - 270.0).abs() < 1e-3);
    }

    const ANCHORED: &str = r#"{"versao": 1, "rota": "cenas", "cenas": [
      {"id": "fora", "duracao_s": 30, "capturas": 2, "desenhos_esperados": [5500, 7500],
       "ancora": {"jogador": [-5336.1, 3495.8, 66.7], "rumo": -241, "local": "exterior"},
       "camera": {"fov": 50, "fixa": {"pos": [1, 2, 3], "rumo": 10, "inclinacao": -5}}},
      {"id": "dentro", "duracao_s": 20,
       "ancora": {"jogador": [0, 0, 10], "rumo": 90, "tolerancia_m": 1, "local": "interior", "mostrar_jogador": true}}]}"#;

    #[test]
    fn an_anchored_scene_is_read_as_written() {
        let r = parse(ANCHORED).unwrap();
        assert!(!r.game_view);
        let a = &r.scenes[0];
        let anchor = a.anchor.as_ref().unwrap();
        assert_eq!(anchor.player, [-5336.1, 3495.8, 66.7]);
        assert_eq!(anchor.heading, Some(119.0));
        assert_eq!((anchor.tolerance_m, anchor.place, anchor.show), (0.5, Some(Place::Exterior), false));
        assert_eq!((a.captures, a.draws), (2, Some((5500, 7500))));
        // A still camera: the same pose all along.
        let (keys, blind) = resolve(&a.camera, &mut |_, _| None);
        assert_eq!(blind, 0, "an absolute height reads no map");
        for t in [0.0, 12.3, 30.0, 99.0] {
            let p = pose_at(&keys, t);
            assert_eq!((p.pos, p.rot_deg, p.fov, p.vel), ([1.0, 2.0, 3.0], [-5.0, 0.0, 10.0], 50.0, [0.0; 3]), "{t}");
        }
        // Without a camera: from the player's eyes, the way it faces.
        let b = &r.scenes[1];
        assert_eq!((b.captures, b.draws), (0, None));
        assert_eq!(b.camera.keys[0].height, Height::At(10.7));
        assert_eq!(b.camera.keys[0].heading, 90.0);
        assert_eq!(b.camera.keys[1].t, 20.0);
        assert!(parse(&ANCHORED.replace(r#""rota": "cenas","#, r#""rota": "cenas", "vista": "jogo","#)).unwrap().game_view);
    }

    #[test]
    fn what_is_wrong_in_an_anchor_is_said_with_where() {
        let bad = |from: &str, to: &str| parse(&ANCHORED.replacen(from, to, 1)).unwrap_err();
        assert!(bad("[-5336.1, 3495.8, 66.7]", "[-5336.1, 3495.8]").contains("ancora.jogador"));
        assert!(bad(r#""local": "exterior""#, r#""local": "rua""#).contains("ancora.local"));
        assert!(bad(r#""mostrar_jogador": true"#, r#""mostrar_jogador": 1"#).contains("mostrar_jogador"));
        assert!(bad(r#""capturas": 2"#, r#""capturas": 2.5"#).contains("capturas"));
        assert!(bad("[5500, 7500]", "[7500, 5500]").contains("desenhos_esperados"));
        assert!(bad(r#""fov": 50,"#, r#""fov": 50, "chaves": [],"#).contains("not both"));
        assert!(bad(r#""fov": 50,"#, r#""fov": 50, "foco": "camera+jogador","#).contains("foco"));
        assert!(bad(r#""rota": "cenas","#, r#""rota": "cenas", "vista": "drone","#).contains("vista"));
        // The gameplay camera needs somewhere to hold the player, in every scene.
        assert!(parse(&GOOD.replacen(r#""rota": "teste","#, r#""rota": "teste", "vista": "jogo","#, 1)).unwrap_err().contains("ancora"));
    }

    #[test]
    fn the_anchored_routes_in_the_repository_are_good() {
        for (file, game_view) in [("cenas-ancoradas-v1.json", false), ("cenas-ancoradas-vista-jogo-v1.json", true)] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bench").join(file);
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let r = parse(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(r.game_view, game_view, "{file}");
            assert_eq!(r.scenes.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["motel_exterior", "rua", "interior"], "{file}");
            for s in &r.scenes {
                let a = s.anchor.as_ref().unwrap_or_else(|| panic!("{file}: {} has no anchor", s.id));
                assert!(a.place.is_some() && s.clock.is_some() && s.weather.is_some() && s.captures > 0, "{file}: {}", s.id);
            }
            // (No start asked: the anchor says where the player is.)
            assert_eq!(r.start, None);
        }
    }

    #[test]
    fn the_routes_in_the_repository_are_good() {
        for (file, total) in [("rota-camera-rapido-v1.json", 120.0), ("rota-camera-completo-v1.json", 300.0), ("rota-camera-p10-v1.json", 10.0)] {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/bench").join(file);
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let r = parse(&text).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!(r.total_s(), total, "{file}");
            assert_eq!(r.start.map(|s| s.0), Some([-5356.1, 3484.4, 66.6]), "{file}");
        }
    }
}
