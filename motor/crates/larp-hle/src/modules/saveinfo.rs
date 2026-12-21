//! The saves seen from outside (FAVELA): what the title's saves are, said in the log, kept in
//! restore points and in a state file, and shown by a photo.
//!
//! - **The log.** Each save confirmed, each delete, and each listing of the containers by the
//!   title is one INFO line: the container, its version, its bytes, whether it was saved by hand
//!   or by the game (the u16 at 0x152 of the header `ASAV` that starts blob 0: 0 by hand, 1 by the
//!   game), the mission (UTF-16 at 0x28) and the share done (the float at 0x158).
//! - **The photo.** A save of a container `SARC*` asks `larp_gpu::photo` for a small JPEG of the
//!   next frame, kept at `FAVELA_FOTOS_DIR\<container>\v<N>.jpg` (by default
//!   `%LOCALAPPDATA%\FAVELA\fotos`), never inside the saves' folder.
//! - **Restore points.** When a save is new since the last point and five minutes have gone, and
//!   when the title suspends or ends, a point is made in `FAVELA_PONTOS_DIR` (by default
//!   `%LOCALAPPDATA%\FAVELA\pontos`): `<yyyymmdd-hhmmss>\<TITLE>\saves\...` with a hard link to
//!   each file of each container's committed version (staged as `.new`, then renamed), and the
//!   `favela-backup.json` the launcher reads. The same layout as a launcher's backup, so
//!   `SaveStore.Restore` takes it; outside the data folder, because it refuses a source inside.
//!   The 24 newest are kept, and the newest of each of the last 14 days.
//! - **The state file.** `saves-estado.json` beside the saves' folder (written to a temporary,
//!   renamed): the folder in use, whether it is inside an app's package (a program opened from a
//!   packaged app, as Claude's, has its `AppData` redirected), the containers, the last save by
//!   hand and the last by the game, the points.
//!
//! Every save operation is under `xgamesave`'s lock when it calls here.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A point is made at most this often (when saves are new).
const EVERY: Duration = Duration::from_secs(300);
/// How many points are kept, the newest, and for how many days the newest of each is kept too.
const POINTS_KEPT: usize = 24;
const POINT_DAYS: i64 = 14;
/// The photo of one container is taken at most this often (a game that saves each minute is not
/// to be photographed each minute); one saved by hand always is.
const PHOTO_EVERY: Duration = Duration::from_secs(60);
/// How much of blob 0 is read for the header.
pub(super) const HEAD: usize = 0x180;

/// One container's committed version, as the saves' module lists it.
#[derive(Clone, Debug)]
pub(super) struct Listed {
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
pub(super) struct Header {
    /// When it was saved: the u32 at 0x20 of the header, seconds since 1970 (UTC).
    pub unix: Option<u32>,
    /// By hand (`Some(true)`), by the game, or not known.
    pub manual: Option<bool>,
    pub mission: String,
    pub percent: Option<f32>,
}

/// The header `ASAV` of blob 0: the time of the save at 0x20 (u32, seconds since 1970 UTC), the mission at 0x28 (UTF-16, to its end or the first zero), the
/// by-hand flag at 0x152 (u16: 0 by hand, 1 by the game) and the share at 0x158 (a float).
pub(super) fn parse_header(blob0: &[u8]) -> Option<Header> {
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
pub(super) fn is_manual(name: &str, header: Option<&Header>) -> Option<bool> {
    if let Some(manual) = header.and_then(|h| h.manual) {
        return Some(manual);
    }
    let slot = name.strip_prefix("SARC")?;
    let number: u32 = slot.parse().ok().filter(|_| slot.len() == 4)?;
    Some(number < 15)
}

/// The photo is taken for the containers of saves proper.
pub(super) fn is_save_slot(name: &str) -> bool {
    name.starts_with("SARC")
}

/// How many of the containers are slots of saves (by hand or automatic), what the title's start
/// screen goes on from; the others (`Player`, `SettingsProfileSettings`) are no save to continue.
pub(super) fn to_continue(listed: &[Listed]) -> usize {
    listed.iter().filter(|l| is_save_slot(&l.name)).count()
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
pub(super) fn unix_now() -> i64 {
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
pub(super) fn point_name(seconds: i64) -> String {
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

/// The points to remove: of those named as points (newest by name first), the [`POINTS_KEPT`] newest
/// stay, and the newest of each of the last [`POINT_DAYS`] days (`today` in days since 1970).
fn points_to_remove(names: &[String], today: i64) -> Vec<String> {
    let mut points: Vec<(i64, &str)> = names.iter().filter_map(|n| point_key(n)).collect();
    points.sort_unstable_by(|a, b| b.1.cmp(a.1));
    let mut kept: Vec<&str> = points.iter().take(POINTS_KEPT).map(|p| p.1).collect();
    let mut days = Vec::new();
    for &(day, name) in &points {
        if today - day < POINT_DAYS && !days.contains(&day) {
            days.push(day);
            kept.push(name);
        }
    }
    points.iter().map(|p| p.1).filter(|n| !kept.contains(n)).map(str::to_owned).collect()
}

/// What a point of the launcher's `Backup` says (`favela-backup.json`).
fn backup_json(folder: &Path, seconds: i64, files: u64, bytes: u64, origin: &Path) -> String {
    format!(
        "{{\n  \"Folder\": {},\n  \"When\": {},\n  \"Reason\": \"ponto\",\n  \"Files\": {files},\n  \"Bytes\": {bytes},\n  \"Origin\": {},\n  \"Order\": {seconds},\n  \"Automatic\": false\n}}",
        quote(&folder.to_string_lossy()),
        quote(&rfc3339(seconds)),
        quote(&origin.to_string_lossy()),
    )
}

/// A point of `listed` under `points` at `seconds`, for the title folder `title` (`7952987A`) whose
/// saves are `saves`: staged as `<name>.new`, renamed when whole. Its name and the files and bytes.
fn make_point(listed: &[Listed], points: &Path, saves: &Path, title: &str, seconds: i64) -> std::io::Result<(String, u64, u64)> {
    std::fs::create_dir_all(points)?;
    let base = point_name(seconds);
    let mut name = base.clone();
    let mut n = 2;
    while points.join(&name).exists() {
        name = format!("{base}-{n}");
        n += 1;
    }
    let staged = points.join(format!("{name}.new"));
    let _ = std::fs::remove_dir_all(&staged);
    let (mut files, mut bytes) = (0u64, 0u64);
    let result = (|| -> std::io::Result<()> {
        for l in listed {
            let to = staged.join(title).join("saves").join(&l.user).join(&l.config).join(&l.folder).join(format!("v{}", l.number));
            std::fs::create_dir_all(&to)?;
            for entry in std::fs::read_dir(&l.dir)? {
                let entry = entry?;
                if !entry.file_type()?.is_file() {
                    continue;
                }
                let target = to.join(entry.file_name());
                // The files of a version never change in place: one name more for the same data.
                std::fs::hard_link(entry.path(), &target).or_else(|_| std::fs::copy(entry.path(), &target).map(drop))?;
                files += 1;
                bytes += entry.metadata()?.len();
            }
        }
        let origin = saves.parent().and_then(Path::parent).unwrap_or(saves);
        std::fs::write(staged.join("favela-backup.json"), backup_json(&points.join(&name), seconds, files, bytes, origin))?;
        std::fs::rename(&staged, points.join(&name))
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&staged);
        return Err(e);
    }
    Ok((name, files, bytes))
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

/// Removes the points past the rotation, and leftover staged ones.
fn prune_points(points: &Path, seconds: i64) {
    for entry in std::fs::read_dir(points).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".new") && point_key(&name).is_some() {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    let today = (seconds + local_offset_minutes(seconds) * 60).div_euclid(86_400);
    for name in points_to_remove(&point_names(points), today) {
        match std::fs::remove_dir_all(points.join(&name)) {
            Ok(()) => tracing::info!(point = %name, "game save: restore point removed (past the rotation)"),
            Err(e) => tracing::warn!(point = %name, %e, "game save: restore point not removed"),
        }
    }
}

// ---------------------------------------------------------------- state

struct State {
    saves: Option<PathBuf>,
    /// A save is new since the last point.
    dirty: bool,
    last_point: Option<Instant>,
    photos: Vec<(String, Instant)>,
    ticker: bool,
}

static STATE: Mutex<State> = Mutex::new(State { saves: None, dirty: false, last_point: None, photos: Vec::new(), ticker: false });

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
pub(super) fn gallery_dir() -> Option<PathBuf> {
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
pub(super) fn inside_package(path: &Path) -> bool {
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

/// A point of the saves now, if there are saves and a place for it. `why` goes to the log.
fn point_now(saves: &Path, listed: &[Listed], why: &str) {
    if larp_gpu::bench::product() {
        return;
    }
    let Some(points) = points_dir() else {
        tracing::warn!("game save: no place for restore points (no FAVELA_PONTOS_DIR, no LOCALAPPDATA)");
        return;
    };
    let Some(title) = saves.parent().and_then(Path::file_name).map(|t| t.to_string_lossy().to_uppercase()) else { return };
    if listed.is_empty() {
        return;
    }
    if is_inside(&points, data_folder(saves)) {
        tracing::warn!(points = %points.display(), "game save: the restore points' folder is inside the data folder: none made (the launcher refuses such a source)");
        return;
    }
    let now = unix_now();
    match make_point(listed, &points, saves, &title, now) {
        Ok((name, files, bytes)) => {
            tracing::info!(point = %name, files, bytes, why, folder = %points.display(), "game save: restore point made");
            let mut s = state();
            s.dirty = false;
            s.last_point = Some(Instant::now());
            drop(s);
            prune_points(&points, now);
        }
        Err(e) => tracing::warn!(%e, folder = %points.display(), "game save: restore point not made"),
    }
}

fn line(l: &Listed) -> String {
    format!("{} v{} {} B {}", l.name, l.number, l.bytes, l.kind())
}

// ---------------------------------------------------------------- what xgamesave tells

/// The provider is open: the folder in use is said, the state written, the ticker started.
pub(super) fn opened(saves: &Path, listed: &[Listed]) {
    let package = inside_package(saves);
    tracing::info!(
        saves = %saves.display(),
        inside_package = package,
        containers = listed.len(),
        list = %listed.iter().map(line).collect::<Vec<_>>().join("; "),
        "game save: the folder of the saves in use"
    );
    // `LARP_AUTO_START` answers the start screen only with a save to continue from.
    super::gameinput::autostart::saves_listed(to_continue(listed), listed.len());
    if package {
        tracing::warn!(saves = %saves.display(), "game save: this folder is inside an app's package (AppData redirected): it is not the real one the launcher shows");
    }
    let start = {
        let mut s = state();
        s.saves = Some(saves.to_owned());
        !std::mem::replace(&mut s.ticker, true)
    };
    write_state(saves, listed, unix_now());
    if start {
        let spawned = std::thread::Builder::new().name("favela-save-points".into()).spawn(|| loop {
            std::thread::sleep(Duration::from_secs(20));
            super::xgamesave::tick();
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "game save: no thread for the restore points' clock: they are made at each save and at the end");
        }
    }
}

/// A save of container `name` was confirmed as version `number`; `listed` is every container now.
/// Returns whether it was a save by hand of a slot (the caller counts it for the achievement).
pub(super) fn saved(saves: &Path, listed: &[Listed], name: &str, number: u64) -> bool {
    let now = unix_now();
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
    let due = {
        let mut s = state();
        s.saves = Some(saves.to_owned());
        s.dirty = true;
        s.last_point.is_none_or(|t| t.elapsed() >= EVERY)
    };
    if is_save_slot(name) {
        ask_photo(saves, name, number, manual == Some(true), header.as_ref());
    }
    write_state(saves, listed, now);
    if due {
        point_now(saves, listed, "five minutes since the last, and a new save");
        write_state(saves, listed, unix_now());
    }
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
    // FAVELA (20/12): no photo and no restore point of the copy the benchmark runs on.
    if larp_gpu::bench::product() {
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
    larp_gpu::photo::request(photos.join(super::xgamesave::file_name_of(name)).join(format!("v{number}.jpg")), meta);
    #[cfg(test)]
    let _ = (photos, number, meta);
}

/// Container `name` was deleted by the title (kept in `.apagadas`).
pub(super) fn deleted(saves: &Path, listed: &[Listed], name: &str) {
    tracing::info!(container = %name, remaining = listed.len(), "game save: container deleted by the title");
    state().dirty = true;
    write_state(saves, listed, unix_now());
}

/// The title listed the containers (once for each listing).
pub(super) fn enumerated(listed: &[Listed]) {
    tracing::info!(
        containers = listed.len(),
        list = %listed.iter().map(line).collect::<Vec<_>>().join("; "),
        "game save: the title listed its containers"
    );
    super::gameinput::autostart::saves_listed(to_continue(listed), listed.len());
}

/// The clock: a point if a save is new since the last and five minutes have gone.
pub(super) fn tick(saves: &Path, listed: &[Listed]) {
    let due = {
        let s = state();
        s.dirty && s.last_point.is_none_or(|t| t.elapsed() >= EVERY)
    };
    if due {
        point_now(saves, listed, "the clock: a new save and five minutes since the last");
        write_state(saves, listed, unix_now());
    }
}

/// The title suspends or ends: the last saves are made a point if any is new.
pub(super) fn finish(saves: &Path, listed: &[Listed]) {
    if state().dirty {
        point_now(saves, listed, "the title suspends or ends");
        write_state(saves, listed, unix_now());
    }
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
    fn only_slots_of_saves_are_a_save_to_continue_from() {
        let dir = PathBuf::from("x");
        // The launcher's preparation: an empty profile.
        assert_eq!(to_continue(&[]), 0);
        // The profile and the options are no save to continue from.
        let profile = [listed("Player", 104, Vec::new(), dir.clone(), 0), listed("SettingsProfileSettings", 17, Vec::new(), dir.clone(), 0)];
        assert_eq!(to_continue(&profile), 0);
        // 14/12's queue copy: two slots (one by hand, one automatic) beside them.
        let full = [
            listed("Player", 104, Vec::new(), dir.clone(), 0),
            listed("SARC0000", 12, Vec::new(), dir.clone(), 0),
            listed("SARC0015", 662, Vec::new(), dir.clone(), 0),
            listed("SettingsProfileSettings", 17, Vec::new(), dir, 0),
        ];
        assert_eq!(to_continue(&full), 2);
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

    /// 24 and one a day for 14 days.
    #[test]
    fn the_rotation_keeps_24_and_one_a_day() {
        let today = days_of(2026, 12, 9);
        let name_at = |back: i64, hour: i64| {
            let (y, mo, d, ..) = civil((today - back) * 86_400);
            format!("{y:04}{mo:02}{d:02}-{hour:02}0000")
        };
        // Today: 30 points, every ten minutes from 00:00.
        let mut names: Vec<String> = (0..30).map(|i| format!("20261209-{:02}{:02}00", i / 6, i % 6 * 10)).collect();
        // The thirteen days before: three points each; twenty days before: two; a stray folder.
        for back in 1..=13 {
            names.extend([8, 12, 20].map(|h| name_at(back, h)));
        }
        names.extend([name_at(20, 10), name_at(20, 11), "notes".to_string()]);
        let gone = points_to_remove(&names, today);
        assert!(!gone.contains(&"notes".to_string()), "folders not named as points stay");
        assert!(gone.contains(&name_at(20, 10)) && gone.contains(&name_at(20, 11)), "past 14 days and past 24: gone");
        // Of today's 30 only the 24 newest stay.
        let today_kept = (0..30).map(|i| format!("20261209-{:02}{:02}00", i / 6, i % 6 * 10)).filter(|n| !gone.contains(n)).count();
        assert_eq!(today_kept, 24);
        assert!(!gone.contains(&"20261209-045000".to_string()), "the newest of today stays");
        assert!(gone.contains(&"20261209-000000".to_string()), "the oldest of today is past 24");
        // One a day: the newest of each of the thirteen days before stays, the others go.
        for back in [1, 7, 13] {
            assert!(!gone.contains(&name_at(back, 20)), "day -{back}: the newest stays");
            assert!(gone.contains(&name_at(back, 8)) && gone.contains(&name_at(back, 12)), "day -{back}: the others go");
        }
        assert_eq!(gone.len(), 6 + 13 * 2 + 2);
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
    fn a_point_is_the_layout_the_launcher_restores() {
        let (root, saves, all) = world("point");
        let points = root.join("pontos");
        let (name, files, bytes) = make_point(&all, &points, &saves, "7952987A", 1_796_747_999).unwrap();
        assert_eq!(files, 9);
        assert!(bytes > 0);
        let point = points.join(&name);
        assert!(!points.join(format!("{name}.new")).exists());
        let v = point.join("7952987A").join("saves").join("0009000000000001").join("cfg").join("SARC0000~0123456789abcdef").join("v4");
        assert_eq!(std::fs::read(v.join("1")).unwrap(), b"header");
        assert!(v.join("manifest").is_file());
        let json = std::fs::read_to_string(point.join("favela-backup.json")).unwrap();
        assert!(well_formed(&json) && json.contains("\"Reason\": \"ponto\"") && json.contains("\"Files\": 9"), "{json}");
        assert!(json.contains(&quote(&root.join("data").to_string_lossy())), "the origin is the data folder: {json}");
        // A second point in the same second gets its own name.
        let (again, _, _) = make_point(&all, &points, &saves, "7952987A", 1_796_747_999).unwrap();
        assert_ne!(again, name);
        assert_eq!(point_names(&points).len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_save_is_said_marks_the_state_and_makes_the_first_point() {
        let (root, saves, all) = world("saved");
        // SAFETY: tests of this module are the only ones to set these.
        unsafe {
            std::env::set_var("FAVELA_PONTOS_DIR", root.join("pontos"));
            std::env::set_var("FAVELA_FOTOS_DIR", root.join("fotos"));
        }
        let by_hand = saved(&saves, &all, "SARC0000", 4);
        assert!(by_hand);
        assert!(!saved(&saves, &all, "SARC0015", 246), "the game's save is not counted");
        assert!(!saved(&saves, &all, "Player", 73));
        assert!(!saved(&saves, &all, "Missing", 1));
        let names = point_names(&root.join("pontos"));
        assert_eq!(names.len(), 1, "the first save makes a point at once; the next ones are within five minutes: {names:?}");
        let state = std::fs::read_to_string(saves.parent().unwrap().join("saves-estado.json")).unwrap();
        assert!(well_formed(&state) && state.contains("SARC0000") && state.contains(&names[0]), "{state}");
        assert!(!state.contains(".new"));
        assert!(self::state().dirty, "the saves after the point are new again");
        // A delete marks it too, and the end makes a point of what is new.
        deleted(&saves, &all[..2], "Player");
        assert!(self::state().dirty);
        finish(&saves, &all);
        assert!(!self::state().dirty);
        assert_eq!(point_names(&root.join("pontos")).len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }
}
