//! The saves seen from outside (FAVELA): what the title's saves are, said in the log, kept in
//! a state file, and shown by a photo. (The restore points are `system/pontos.rs`'.)
//!
//! - **The log.** Each save confirmed, each delete, and each listing of the containers by the
//!   title is one INFO line: the container, its version, its bytes, whether it was saved by hand
//!   or by the game (the u16 at 0x152 of the header `ASAV` that starts blob 0: 0 by hand, 1 by the
//!   game), the mission (UTF-16 at 0x28) and the share done (the float at 0x158).
//! - **The photo.** A save of a container `SARC*` asks `super::foto` for a small JPEG of the
//!   next frame, kept at `FAVELA_FOTOS_DIR\<container>\v<N>.jpg` (by default
//!   `%LOCALAPPDATA%\FAVELA\fotos`), never inside the saves' folder.
//! - **The state file.** `saves-estado.json` beside the saves' folder (written to a temporary,
//!   renamed): the folder in use, whether it is inside an app's package (a program opened from a
//!   packaged app, as Claude's, has its `AppData` redirected), the containers, the last save by
//!   hand and the last by the game, the points.
//!
//! Every save operation has its turn (`system/saves.rs`) when it calls here.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The photo of one container is taken at most this often (a game that saves each minute is not
/// to be photographed each minute); one saved by hand always is.
const PHOTO_EVERY: Duration = Duration::from_secs(60);
/// How much of blob 0 is read for the header.
pub(crate) const HEAD: usize = 0x180;

/// One container's committed version, as the saves' module lists it.
#[derive(Clone, Debug)]
pub(crate) struct Listed {
    /// The user's and the service configuration's folders, and the container's, under the saves.
    pub user: String,
    pub config: String,
    pub folder: String,
    pub name: String,
    pub display: String,
    pub number: u64,
    /// `<container>/v<N>`.
    pub dir: PathBuf,
    pub bytes: u64,
    /// When the manifest was written, seconds since 1970.
    pub modified: i64,
    pub blobs: usize,
    /// The first bytes of blob 0.
    pub head: Vec<u8>,
}

/// What the header of a save says.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Header {
    /// When it was saved: the u32 at 0x20 of the header, seconds since 1970 (UTC).
    pub unix: Option<u32>,
    /// By hand (`Some(true)`), by the game, or not known.
    pub manual: Option<bool>,
    pub mission: String,
    pub percent: Option<f32>,
}

/// The header `ASAV` of blob 0: the time of the save at 0x20 (u32, seconds since 1970 UTC), the mission at 0x28 (UTF-16, to its end or the first zero), the
/// by-hand flag at 0x152 (u16: 0 by hand, 1 by the game) and the share at 0x158 (a float).
pub(crate) fn parse_header(blob0: &[u8]) -> Option<Header> {
    if blob0.get(..4)? != b"ASAV" {
        return None;
    }
    let units: Vec<u16> = blob0
        .get(0x28..0x150.min(blob0.len()))
        .unwrap_or_default()
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    let manual = blob0.get(0x152..0x154).map(|b| u16::from_le_bytes([b[0], b[1]])).and_then(|f| match f {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    });
    let percent = blob0
        .get(0x158..0x15c)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .filter(|p| p.is_finite() && (0.0..=1000.0).contains(p));
    let unix = blob0.get(0x20..0x24).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).filter(|&u| u != 0);
    Some(Header { unix, manual, mission: String::from_utf16_lossy(&units), percent })
}

/// Whether a save of `name` with `header` is by hand: the header says; else the container's name
/// (slots `SARC0000` to `SARC0014` are by hand, `SARC0015` is the game's); none for the others
/// (the player's profile, the settings).
pub(crate) fn is_manual(name: &str, header: Option<&Header>) -> Option<bool> {
    if let Some(manual) = header.and_then(|h| h.manual) {
        return Some(manual);
    }
    let slot = name.strip_prefix("SARC")?;
    let number: u32 = slot.parse().ok().filter(|_| slot.len() == 4)?;
    Some(number < 15)
}

/// The photo is taken for the containers of saves proper.
pub(crate) fn is_save_slot(name: &str) -> bool {
    name.starts_with("SARC")
}

impl Listed {
    fn header(&self) -> Option<Header> {
        parse_header(&self.head)
    }

    fn manual(&self) -> Option<bool> {
        is_manual(&self.name, self.header().as_ref())
    }

    /// `manual`, `auto` or `other`, as the log and the file say it.
    fn kind(&self) -> &'static str {
        match self.manual() {
            Some(true) => "manual",
            Some(false) => "auto",
            None => "other",
        }
    }
}

// ---------------------------------------------------------------- time

/// Seconds since 1970 now.
pub(crate) fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The PC's offset from UTC at `seconds` (minutes, east positive).
fn local_offset_minutes(seconds: i64) -> i64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::FileTimeToLocalFileTime;
    const UNIX_AT: u64 = 116_444_736_000_000_000;
    let ticks = UNIX_AT + seconds.max(0) as u64 * 10_000_000;
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    // SAFETY: two valid FILETIMEs.
    if unsafe { FileTimeToLocalFileTime(&utc, &mut local) } == 0 {
        return 0;
    }
    let local = u64::from(local.dwHighDateTime) << 32 | u64::from(local.dwLowDateTime);
    (local as i64 - ticks as i64) / 600_000_000
}

/// A civil date and time from seconds since 1970 (a proleptic Gregorian calendar).
fn civil(seconds: i64) -> (i64, i64, i64, i64, i64, i64) {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3_600, rest % 3_600 / 60, rest % 60)
}

/// Days since 1970 of a civil date.
fn days_of(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `2026-12-09T03:12:45+01:00`: `seconds` (UTC) as the PC's local time with its offset.
fn rfc3339(seconds: i64) -> String {
    let offset = local_offset_minutes(seconds);
    let (y, mo, d, h, mi, s) = civil(seconds + offset * 60);
    let sign = if offset < 0 { '-' } else { '+' };
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}{sign}{:02}:{:02}", offset.abs() / 60, offset.abs() % 60)
}

/// The name of a point made at `seconds` (UTC): the PC's local time, `yyyymmdd-hhmmss`.
pub(crate) fn point_name(seconds: i64) -> String {
    let (y, mo, d, h, mi, s) = civil(seconds + local_offset_minutes(seconds) * 60);
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}")
}

// ---------------------------------------------------------------- points

/// The days (since 1970) and the whole name of a point's folder name; none for another name.
fn point_key(name: &str) -> Option<(i64, &str)> {
    let b = name.as_bytes();
    if b.len() < 15 || b[8] != b'-' || !b[..15].iter().enumerate().all(|(i, c)| i == 8 || c.is_ascii_digit()) {
        return None;
    }
    let n = |r: std::ops::Range<usize>| name[r].parse::<i64>().ok();
    Some((days_of(n(0..4)?, n(4..6)?, n(6..8)?), name))
}

/// The names of the points in `points`, newest first (the ones named as points).
fn point_names(points: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(points)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| point_key(n).is_some())
        .collect();
    names.sort_unstable_by(|a, b| b.cmp(a));
    names
}

// ---------------------------------------------------------------- state

struct State {
    saves: Option<PathBuf>,
    photos: Vec<(String, Instant)>,
}

static STATE: Mutex<State> = Mutex::new(State { saves: None, photos: Vec::new() });

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `FAVELA_PONTOS_DIR`, else `%LOCALAPPDATA%\FAVELA\pontos`.
fn points_dir() -> Option<PathBuf> {
    folder_from("FAVELA_PONTOS_DIR", "pontos")
}

/// `FAVELA_FOTOS_DIR`, else `%LOCALAPPDATA%\FAVELA\fotos`.
fn photos_dir() -> Option<PathBuf> {
    folder_from("FAVELA_FOTOS_DIR", "fotos")
}

/// The launcher's gallery, where the photos the title takes go: `galeria` in
/// the photos' folder. None (said in the log) with no photos' folder, or with
/// one inside the data folder of the saves in use, as for the saves' photos:
/// nothing of ours removes a photo from the gallery, and none is to pile up
/// among the saves.
pub(crate) fn gallery_dir() -> Option<PathBuf> {
    let saves = state().saves.clone();
    gallery_in(photos_dir(), saves.as_deref())
}

/// The gallery in `photos`, unless that is inside the data folder of `saves`
/// (when known).
fn gallery_in(photos: Option<PathBuf>, saves: Option<&Path>) -> Option<PathBuf> {
    let Some(photos) = photos else {
        tracing::warn!("screenshot: no folder for the gallery (neither FAVELA_FOTOS_DIR nor LOCALAPPDATA)");
        return None;
    };
    if let Some(saves) = saves
        && is_inside(&photos, data_folder(saves))
    {
        tracing::warn!(photos = %photos.display(), "screenshot: the photos' folder is inside the data folder: no gallery there");
        return None;
    }
    Some(photos.join("galeria"))
}

/// The data folder of `saves` (`<data>\<title>\<saves>`): no folder of ours goes in it.
fn data_folder(saves: &Path) -> &Path {
    saves.parent().and_then(Path::parent).unwrap_or(saves)
}

fn folder_from(variable: &str, default: &str) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(variable).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|l| PathBuf::from(l).join("FAVELA").join(default))
}

/// `path` lowercased with `\` for the separator, for comparing places.
fn flat(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Whether `inner` is `outer` or inside it.
fn is_inside(inner: &Path, outer: &Path) -> bool {
    let (inner, outer) = (flat(inner), flat(outer));
    inner == outer || inner.starts_with(&format!("{outer}\\"))
}

/// Whether `path` is inside an app's package storage (`...\Packages\<app>\LocalCache\...`): the
/// folder a packaged app's programs get for `AppData`, apart from the real one.
pub(crate) fn inside_package(path: &Path) -> bool {
    let p = flat(path);
    p.contains("\\packages\\") && p.contains("\\localcache\\")
}

/// A string of JSON.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn entry_json(l: &Listed) -> String {
    let h = l.header();
    let mission = h.as_ref().map_or(String::new(), |h| h.mission.clone());
    let percent = h.as_ref().and_then(|h| h.percent).map_or("null".to_owned(), |p| format!("{p:.2}"));
    format!(
        "{{\"nome\": {}, \"nome_exibido\": {}, \"versao\": {}, \"bytes\": {}, \"modificado\": {}, \"missao\": {}, \"porcentagem\": {percent}, \"tipo\": {}}}",
        quote(&l.name),
        quote(&l.display),
        l.number,
        l.bytes,
        quote(&rfc3339(l.modified)),
        quote(&mission),
        quote(l.kind())
    )
}

/// The newest of `listed` of a `kind` (by the time its manifest was written), as JSON or `null`.
fn latest_json(listed: &[Listed], kind: &str) -> String {
    listed
        .iter()
        .filter(|l| l.kind() == kind)
        .max_by_key(|l| l.modified)
        .map_or("null".to_owned(), |l| format!("{{\"nome\": {}, \"versao\": {}, \"modificado\": {}}}", quote(&l.name), l.number, quote(&rfc3339(l.modified))))
}

/// `saves-estado.json`'s text.
fn state_json(saves: &Path, listed: &[Listed], points: &Path, point_names: &[String], seconds: i64) -> String {
    let entries: Vec<String> = listed.iter().map(|l| format!("    {}", entry_json(l))).collect();
    let names: Vec<String> = point_names.iter().map(|n| format!("    {}", quote(n))).collect();
    let list = |items: &[String]| if items.is_empty() { "[]".to_owned() } else { format!("[\n{}\n  ]", items.join(",\n")) };
    format!(
        "{{\n  \"versao\": 1,\n  \"atualizado\": {},\n  \"pasta_saves\": {},\n  \"dentro_de_pacote\": {},\n  \"containers\": {},\n  \"ultimo_manual\": {},\n  \"ultimo_automatico\": {},\n  \"pasta_pontos\": {},\n  \"pontos\": {}\n}}\n",
        quote(&rfc3339(seconds)),
        quote(&saves.to_string_lossy()),
        inside_package(saves),
        list(&entries),
        latest_json(listed, "manual"),
        latest_json(listed, "auto"),
        quote(&points.to_string_lossy()),
        list(&names)
    )
}

/// Writes the state file beside the saves' folder (a temporary, then a rename).
fn write_state(saves: &Path, listed: &[Listed], seconds: i64) {
    let Some(title) = saves.parent() else { return };
    let points = points_dir().unwrap_or_default();
    let text = state_json(saves, listed, &points, &point_names(&points), seconds);
    let (path, temporary) = (title.join("saves-estado.json"), title.join("saves-estado.json.new"));
    if let Err(e) = std::fs::write(&temporary, text).and_then(|()| std::fs::rename(&temporary, &path)) {
        tracing::warn!(path = %path.display(), %e, "game save: the state file was not written");
    }
}

fn line(l: &Listed) -> String {
    format!("{} v{} {} B {}", l.name, l.number, l.bytes, l.kind())
}

// ---------------------------------------------------------------- what the saves tell

/// The provider is open: the folder in use is said, the state written.
pub(crate) fn opened(saves: &Path, listed: &[Listed]) {
    let package = inside_package(saves);
    tracing::info!(
        saves = %saves.display(),
        inside_package = package,
        containers = listed.len(),
        list = %listed.iter().map(line).collect::<Vec<_>>().join("; "),
        "game save: the folder of the saves in use"
    );
    if package {
        tracing::warn!(saves = %saves.display(), "game save: this folder is inside an app's package (AppData redirected): it is not the real one the launcher shows");
    }
    state().saves = Some(saves.to_owned());
    write_state(saves, listed, unix_now());
}

/// A save of container `name` was confirmed as version `number`; `listed` is every container now.
/// Returns whether it was a save by hand of a slot (the caller counts it for the achievement).
pub(crate) fn saved(saves: &Path, listed: &[Listed], name: &str, number: u64) -> bool {
    let Some(l) = listed.iter().find(|l| l.name == name) else { return false };
    let header = l.header();
    let manual = is_manual(name, header.as_ref());
    tracing::info!(
        container = %name,
        version = number,
        bytes = l.bytes,
        kind = l.kind(),
        mission = %header.as_ref().map_or("", |h| h.mission.as_str()),
        percent = ?header.as_ref().and_then(|h| h.percent),
        blobs = l.blobs,
        "game save: confirmed"
    );
    state().saves = Some(saves.to_owned());
    if is_save_slot(name) {
        ask_photo(saves, name, number, manual == Some(true), header.as_ref());
    }
    write_state(saves, listed, unix_now());
    manual == Some(true) && is_save_slot(name)
}

/// The line of JSON kept beside a photo, which the launcher matches the photo to its save by:
/// `{"unix": <the time of the save, from the header>, "pct": <the share>}` (`pct` only if known);
/// none if the header has no time.
fn photo_meta(header: Option<&Header>) -> Option<String> {
    let h = header?;
    let unix = h.unix?;
    Some(match h.percent {
        Some(p) => format!("{{\"unix\": {unix}, \"pct\": {p:.2}}}"),
        None => format!("{{\"unix\": {unix}}}"),
    })
}

/// Asks for the photo of the next frame, at `<photos>/<container>/v<number>.jpg`.
fn ask_photo(saves: &Path, name: &str, number: u64, by_hand: bool, header: Option<&Header>) {
    if !is_the_players(saves) {
        return;
    }
    let meta = photo_meta(header);
    let Some(photos) = photos_dir() else { return };
    if is_inside(&photos, data_folder(saves)) {
        tracing::warn!(photos = %photos.display(), "game save: the photos' folder is inside the data folder: no photo");
        return;
    }
    {
        let mut s = state();
        let at = s.photos.iter().position(|(n, _)| n == name);
        if !by_hand && at.is_some_and(|i| s.photos[i].1.elapsed() < PHOTO_EVERY) {
            return;
        }
        match at {
            Some(i) => s.photos[i].1 = Instant::now(),
            None => s.photos.push((name.to_owned(), Instant::now())),
        }
    }
    #[cfg(not(test))]
    super::foto::request(photos.join(file_name_of(name)).join(format!("v{number}.jpg")), meta);
    #[cfg(test)]
    let _ = (photos, number, meta);
}

/// Container `name` was deleted by the title (kept in `.apagadas`).
pub(crate) fn deleted(saves: &Path, listed: &[Listed], name: &str) {
    tracing::info!(container = %name, remaining = listed.len(), "game save: container deleted by the title");
    write_state(saves, listed, unix_now());
}

/// The folder of a container's photos: letters, digits, `-` and `_` of its name stay, any other byte is `%XX`.
#[cfg_attr(test, allow(dead_code))]
fn file_name_of(name: &str) -> String {
    let safe = |b: u8| if b.is_ascii_alphanumeric() || b == b'-' || b == b'_' { char::from(b).to_string() } else { format!("%{b:02X}") };
    name.bytes().map(safe).collect()
}

/// Whether `saves` are the player's own (`<data>\7952987A\saves`). Another profile's, or the benchmark's, lie deeper: photos are only of
/// the first one's, or the photos of two players would take each other's place.
fn is_the_players(saves: &Path) -> bool {
    saves.parent().and_then(Path::file_name).is_some_and(|title| title.len() == 8 && title.to_string_lossy().bytes().all(|b| b.is_ascii_hexdigit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(manual: u16, mission: &str, percent: f32) -> Vec<u8> {
        let mut b = vec![0u8; 0x160];
        b[..4].copy_from_slice(b"ASAV");
        b[4] = 2;
        b[0x20..0x24].copy_from_slice(&1_796_747_999u32.to_le_bytes());
        for (i, u) in mission.encode_utf16().enumerate() {
            b[0x28 + i * 2..0x2a + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        b[0x152..0x154].copy_from_slice(&manual.to_le_bytes());
        b[0x158..0x15c].copy_from_slice(&percent.to_le_bytes());
        b
    }

    fn listed(name: &str, number: u64, head: Vec<u8>, dir: PathBuf, modified: i64) -> Listed {
        Listed { user: "0009000000000001".into(), config: "cfg".into(), folder: format!("{name}~0123456789abcdef"), name: name.into(), display: String::new(), number, dir, bytes: 100, modified, blobs: 2, head }
    }

    #[test]
    fn the_header_says_by_hand_mission_and_share() {
        let h = parse_header(&header(0, "Feng Shui", 10.89)).unwrap();
        assert_eq!(h, Header { unix: Some(1_796_747_999), manual: Some(true), mission: "Feng Shui".into(), percent: Some(10.89) });
        let h = parse_header(&header(1, "(Salvamento automático) Feng Shui", 10.89)).unwrap();
        assert_eq!((h.manual, h.mission.as_str()), (Some(false), "(Salvamento automático) Feng Shui"));
        assert_eq!(parse_header(&header(7, "x", 1.0)).unwrap().manual, None);
        assert!(parse_header(b"NOPE and more bytes").is_none());
        assert!(parse_header(b"ASAV").is_some_and(|h| h.manual.is_none() && h.mission.is_empty() && h.percent.is_none()));
        let mut nan = header(0, "x", 0.0);
        nan[0x158..0x15c].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(parse_header(&nan).unwrap().percent, None);
    }

    #[test]
    fn the_photo_is_matched_by_the_time_of_the_save() {
        let h = parse_header(&header(0, "x", 10.89));
        assert_eq!(photo_meta(h.as_ref()).as_deref(), Some("{\"unix\": 1796747999, \"pct\": 10.89}"));
        let none = Header { unix: Some(5), manual: None, mission: String::new(), percent: None };
        assert_eq!(photo_meta(Some(&none)).as_deref(), Some("{\"unix\": 5}"));
        assert_eq!(photo_meta(Some(&Header { unix: None, ..none })), None);
        assert_eq!(photo_meta(None), None);
    }

    #[test]
    fn by_hand_is_the_header_or_the_slot() {
        let manual = parse_header(&header(0, "", 0.0));
        let auto = parse_header(&header(1, "", 0.0));
        assert_eq!(is_manual("SARC0015", manual.as_ref()), Some(true), "the header wins");
        assert_eq!(is_manual("SARC0003", auto.as_ref()), Some(false));
        assert_eq!(is_manual("SARC0003", None), Some(true));
        assert_eq!(is_manual("SARC0015", None), Some(false));
        assert_eq!(is_manual("Player", None), None);
        assert_eq!(is_manual("SARC15", None), None);
        assert!(is_save_slot("SARC0000") && !is_save_slot("Player"));
    }

    #[test]
    fn the_calendar_and_the_names_of_points() {
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil(1_796_747_999), (2026, 12, 8, 16, 39, 59));
        assert_eq!(days_of(1970, 1, 1), 0);
        assert_eq!(days_of(2026, 12, 8), 1_796_747_999 / 86_400);
        assert_eq!(days_of(2000, 3, 1) - days_of(2000, 2, 28), 2);
        assert!(point_key("20261208-163959").is_some());
        assert!(point_key("20261208-163959.new").is_some(), "the staged one is named as a point");
        assert!(point_key("2026-12-08_10-46-47").is_none());
        assert!(point_key("notes").is_none());
        assert_eq!(point_name(0).len(), 15);
        let when = rfc3339(1_796_747_999);
        assert!(when.starts_with("2026-12-08T") && (when.contains('+') || when.contains('-')), "{when}");
    }

    #[test]
    fn places_are_compared_flat_and_packages_are_seen() {
        assert!(is_inside(Path::new(r"C:\Users\x\AppData\Local\FAVELA\data\7952987A"), Path::new(r"c:\users\x\appdata\local\favela\data")));
        assert!(!is_inside(Path::new(r"C:\Users\x\AppData\Local\FAVELA\pontos"), Path::new(r"C:\Users\x\AppData\Local\FAVELA\data")));
        assert!(!is_inside(Path::new(r"C:\a\data2"), Path::new(r"C:\a\data")));
        assert!(is_inside(Path::new(r"C:\a\data"), Path::new(r"C:\a\data\")));
        assert!(inside_package(Path::new(r"C:\Users\x\AppData\Local\Packages\App_x\LocalCache\Local\FAVELA\data\7952987A\saves")));
        assert!(!inside_package(Path::new(r"C:\Users\x\AppData\Local\FAVELA\data\7952987A\saves")));
    }

    #[test]
    fn the_gallery_is_never_inside_the_data_folder() {
        let saves = Path::new(r"C:\x\FAVELA\data\7952987A\saves");
        assert_eq!(data_folder(saves), Path::new(r"C:\x\FAVELA\data"));
        let photos = PathBuf::from(r"C:\x\FAVELA\fotos");
        assert_eq!(gallery_in(Some(photos.clone()), Some(saves)), Some(photos.join("galeria")));
        assert_eq!(gallery_in(Some(photos.clone()), None), Some(photos.join("galeria")), "no saves yet: nothing to be inside");
        assert_eq!(gallery_in(Some(PathBuf::from(r"C:\x\FAVELA\data\fotos")), Some(saves)), None);
        assert_eq!(gallery_in(Some(PathBuf::from(r"c:\x\favela\data")), Some(saves)), None);
        assert_eq!(gallery_in(None, Some(saves)), None);
    }

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(quote("a\"b\\c\nd\u{1}é"), "\"a\\\"b\\\\c\\nd\\u0001é\"");
    }

    /// A tiny checker: balanced brackets and strings, no stray control characters.
    fn well_formed(text: &str) -> bool {
        let (mut depth, mut in_string, mut escaped) = (0i32, false, false);
        for c in text.chars() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_string = false;
                } else if (c as u32) < 0x20 {
                    return false;
                }
            } else {
                match c {
                    '"' => in_string = true,
                    '{' | '[' => depth += 1,
                    '}' | ']' => depth -= 1,
                    _ => {}
                }
                if depth < 0 {
                    return false;
                }
            }
        }
        depth == 0 && !in_string
    }

    fn world(what: &str) -> (PathBuf, PathBuf, Vec<Listed>) {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("larp-saveinfo-{what}-{}-{unique}", std::process::id()));
        let saves = root.join("data").join("7952987A").join("saves");
        let config = saves.join("0009000000000001").join("cfg");
        let mut all = Vec::new();
        for (name, number, manual, mission) in [("SARC0000", 4, 0u16, "Feng Shui"), ("SARC0015", 246, 1, "(Salvamento) Feng Shui"), ("Player", 73, 9, "")] {
            let dir = config.join(format!("{name}~0123456789abcdef")).join(format!("v{number}"));
            std::fs::create_dir_all(&dir).unwrap();
            let head = if name == "Player" { b"plain".to_vec() } else { header(manual, mission, 10.89) };
            std::fs::write(dir.join("0"), &head).unwrap();
            std::fs::write(dir.join("1"), b"header").unwrap();
            std::fs::write(dir.join("manifest"), b"m").unwrap();
            all.push(listed(name, number, head, dir, 1_796_747_999 - number as i64));
        }
        (root, saves, all)
    }

    #[test]
    fn the_state_file_says_what_the_saves_are() {
        let (root, saves, all) = world("state");
        let text = state_json(&saves, &all, &root.join("pontos"), &["20261209-031245".into()], 1_796_747_999);
        assert!(well_formed(&text), "{text}");
        for part in ["\"versao\": 1", "\"dentro_de_pacote\": false", "\"nome\": \"SARC0000\"", "\"tipo\": \"manual\"", "\"tipo\": \"auto\"", "\"tipo\": \"other\"", "\"missao\": \"Feng Shui\"", "\"porcentagem\": 10.89", "\"ultimo_manual\": {\"nome\": \"SARC0000\"", "\"ultimo_automatico\": {\"nome\": \"SARC0015\"", "20261209-031245"] {
            assert!(text.contains(part), "{part} in {text}");
        }
        let empty = state_json(&saves, &[], &root.join("pontos"), &[], 0);
        assert!(well_formed(&empty) && empty.contains("\"ultimo_manual\": null") && empty.contains("\"containers\": []"), "{empty}");
        let packaged = state_json(Path::new(r"C:\U\AppData\Local\Packages\Claude_x\LocalCache\Local\FAVELA\data\7952987A\saves"), &[], Path::new("p"), &[], 0);
        assert!(packaged.contains("\"dentro_de_pacote\": true"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_save_is_said_and_marks_the_state() {
        let (root, saves, all) = world("saved");
        assert!(saved(&saves, &all, "SARC0000", 4));
        assert!(!saved(&saves, &all, "SARC0015", 246), "the game's save is not counted");
        assert!(!saved(&saves, &all, "Player", 73));
        assert!(!saved(&saves, &all, "Missing", 1));
        let file = saves.parent().unwrap().join("saves-estado.json");
        let state = std::fs::read_to_string(&file).unwrap();
        assert!(well_formed(&state) && state.contains("SARC0000") && state.contains("Player"), "{state}");
        deleted(&saves, &all[..2], "Player");
        let state = std::fs::read_to_string(&file).unwrap();
        assert!(well_formed(&state) && !state.contains("Player"), "{state}");
        let _ = std::fs::remove_dir_all(root);
        assert!(is_the_players(Path::new(r"C:\F\data\7952987A\saves")) && !is_the_players(Path::new(r"C:\F\data\7952987A\profiles\p2\saves")));
    }
}
