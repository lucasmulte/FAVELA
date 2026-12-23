//! FAVELA: NVIDIA Reflex 2 Frame Warp, experimental and off by default
//! (`settings.ini` `frame_warp = off|on`, `LARP_FRAME_WARP` wins over it).
//!
//! Idea and approach from skuza-oss/vodka framewarp.rs (GPL-3.0): NGX
//! feature 15 ("latewarp", `nvngx_latewarp.dll`) re-projects the frame
//! being presented to the camera as the newest mouse motion has turned it
//! since that frame read its input, with the four camera matrices (the
//! turned view and projection, the rendered view and projection), the
//! colour without the interface and the frame's depth. Written anew for
//! this tree: the frame's depth and camera come from `crate::dlssfg` (the
//! upscaler dispatch's copies), the colour without the interface from
//! `crate::hudless` (the copy in front of the title's interface composite),
//! the warp is recorded in the present's copy list (`crate::host`), and the
//! motion comes from the native mouse camera (`larp_hle::mousehook`), whose
//! deltas are radians already: no calibration is guessed.
//!
//! Where the input stands: every tick of the title's update thread takes the
//! mouse motion gathered since the last (`mouse_taken`, from
//! `larp_hle`'s mouse), and the running total after each tick is kept under
//! that tick's Reflex frame number (`crate::reflex`). The present of a frame
//! carries the same number, so the motion newer than the frame is the total
//! now, plus what no tick has taken yet, less the total of its tick. That is
//! why Frame Warp needs Reflex on: without its numbers a frame cannot be put
//! beside its input.
//!
//! NVIDIA's component is never part of this program, never fetched from
//! anywhere else than NVIDIA's own update service: NGX's
//! `NVSDK_NGX_UpdateFeature` is asked for feature 15 when no copy is found
//! (the driver puts it under `%ProgramData%\NVIDIA\NGX\models\latewarp`),
//! or the player points at a folder (`LARP_LATEWARP_PATH`, else the DLSS and
//! Streamline folders). Every copy NGX could load is checked first: a valid
//! Authenticode signature (`WinVerifyTrust`) whose signer is
//! [`SIGNER`]; one that fails keeps Frame Warp off for the run, said in the
//! log and the menu. Every module the feature's creation brings into the
//! process is checked the same way after it.
//!
//! It never runs with frame generation (NVIDIA's generator would need the
//! warped picture tagged as its own): while frame generation is asked for,
//! Frame Warp stays off and the menu and the log say so. Off, every hook here
//! is one relaxed load.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};
use windows::core::Interface;

use crate::dlss::{Map, Params, succeeded};
use crate::host::{HostList, transition};

/// NGX's feature number of Frame Warp (`NVSDK_NGX_Feature_Reserved15` in the
/// public header).
pub(crate) const FEATURE: i32 = 15;
/// The component's file name where a folder holds it.
pub const FILE: &str = "nvngx_latewarp.dll";
/// The only signer whose copy is loaded (the certificate's simple name).
pub const SIGNER: &str = "NVIDIA Corporation";
/// Below this turn, in radians, nothing is warped (the picture is the same).
const LEAST_TURN: f64 = 1e-5;
/// The turn's default bound, in degrees: under 2 the component keeps its
/// single-pass gather (as the reference found).
const MOST_DEGREES: f64 = 1.9;

type M4 = [[f64; 4]; 4];

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// The switch.
// ---------------------------------------------------------------------------

static ASKED: AtomicBool = AtomicBool::new(false);

/// The switch's value of a word of the settings file or of `LARP_FRAME_WARP`
/// (`default` is off).
pub fn word(text: &str) -> Option<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "" | "off" | "0" | "default" | "false" | "no" => Some(false),
        "on" | "1" | "true" | "yes" => Some(true),
        _ => None,
    }
}

/// Asks for Frame Warp on or off, from any thread at any time.
pub fn set(on: bool) {
    if ASKED.swap(on, Relaxed) != on {
        tracing::info!(target: "larp_gpu::host", on, "Frame Warp (Reflex 2, experimental): asked {}", if on { "on" } else { "off" });
    }
}

/// Whether Frame Warp is asked for.
#[inline]
pub(crate) fn asked() -> bool {
    ASKED.load(Relaxed)
}

/// Why Frame Warp does not run although asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Held {
    Off = 1,
    /// No NGX (not an NVIDIA card, or DLSS's init failed).
    NoNgx,
    /// Frame generation is asked for: the two never run together.
    FrameGeneration,
    /// The swap chain is Streamline's.
    Streamline,
    /// Reflex is off or the driver refused it.
    NoReflex,
}

/// Whether Frame Warp may run: asked for, NGX there, no frame generation
/// (asked for or still running), not Streamline's swap chain, Reflex on.
pub(crate) fn gate(asked: bool, ngx: bool, generating: bool, streamline: bool, reflex: bool) -> Result<(), Held> {
    if !asked {
        Err(Held::Off)
    } else if !ngx {
        Err(Held::NoNgx)
    } else if generating {
        Err(Held::FrameGeneration)
    } else if streamline {
        Err(Held::Streamline)
    } else if !reflex {
        Err(Held::NoReflex)
    } else {
        Ok(())
    }
}

fn gate_now() -> Result<(), Held> {
    gate(
        asked(),
        crate::dlss::ngx().is_some(),
        crate::dlssfg::asked_any() || crate::dlssfg::generated_each() != 0,
        crate::slfg::live() || crate::xefg::live(),
        crate::reflex::active(),
    )
}

/// Given up for the run (a copy that failed its check, a creation or an
/// evaluation that failed), and why.
static REFUSED: OnceLock<String> = OnceLock::new();

fn refuse(why: String) {
    if REFUSED.set(why.clone()).is_ok() {
        tracing::warn!(target: "larp_gpu::host", "Frame Warp (Reflex 2): stays off for this run: {why}");
    }
}

/// Whether the upscaler's dispatch copies the frame's depth and camera and
/// the interface composite copies the colour without the interface for
/// Frame Warp (frame generation does it for itself when it runs).
#[inline]
pub(crate) fn wants_inputs() -> bool {
    asked() && REFUSED.get().is_none() && gate_now().is_ok()
}

/// At every present of the title: what holds Frame Warp, said in the log
/// when it changes.
pub(crate) fn each_present() {
    static LAST: AtomicU8 = AtomicU8::new(0);
    if !asked() && LAST.load(Relaxed) == 0 {
        return;
    }
    let now = match gate_now() {
        Ok(()) => 0,
        Err(Held::Off) => 0,
        Err(held) => held as u8,
    };
    let was = LAST.swap(now, Relaxed);
    if was == now {
        return;
    }
    let why = match now {
        0 => return,
        n if n == Held::NoNgx as u8 => "no NGX: an NVIDIA card with DLSS ready is needed",
        n if n == Held::FrameGeneration as u8 => "frame generation is on; Frame Warp does not run with it",
        n if n == Held::Streamline as u8 => "the swap chain is Streamline's (frame_generation_backend = streamline)",
        _ => "NVIDIA Reflex is off or the driver refused it; Frame Warp needs it on",
    };
    tracing::info!(target: "larp_gpu::host", "Frame Warp (Reflex 2): off: {why}");
}

// ---------------------------------------------------------------------------
// NVIDIA's component: where it may be, and whether it is NVIDIA's.
// ---------------------------------------------------------------------------

/// Where a copy was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// `LARP_LATEWARP_PATH`.
    Pointed,
    /// A DLSS folder (`LARP_DLSS_PATH`, a component's, the one NGX is given).
    Dlss,
    /// The Streamline folder.
    Streamline,
    /// The program's own folder, which NGX also searches.
    Program,
    /// NVIDIA's update service, under `%ProgramData%\NVIDIA\NGX\models\latewarp`.
    Update,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Pointed => "LARP_LATEWARP_PATH",
            Source::Dlss => "a DLSS folder",
            Source::Streamline => "the Streamline folder",
            Source::Program => "the program's folder",
            Source::Update => "NVIDIA's update (NGX)",
        }
    }
}

/// What a copy's signature says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Trust {
    /// Valid, and signed by [`SIGNER`].
    Nvidia,
    /// `WinVerifyTrust` did not find a valid signature (its code).
    Invalid(u32),
    /// Valid, by someone else.
    Signer(String),
    /// Valid, but no signer's name was read.
    NoSigner,
}

/// The decision on one copy: `code` is `WinVerifyTrust`'s, `signer` the
/// simple name of the certificate that signed it.
pub(crate) fn judge(code: u32, signer: Option<&str>) -> Trust {
    if code != 0 {
        return Trust::Invalid(code);
    }
    match signer.map(str::trim) {
        Some(SIGNER) => Trust::Nvidia,
        Some(other) if !other.is_empty() => Trust::Signer(other.to_owned()),
        _ => Trust::NoSigner,
    }
}

/// A copy found and its check.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub(crate) path: PathBuf,
    pub(crate) source: Source,
    pub(crate) trust: Trust,
}

/// Whether Frame Warp has a component to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Component {
    /// No copy anywhere.
    Missing,
    /// A copy NGX could load is not NVIDIA's: nothing is loaded.
    Refused { path: PathBuf, why: String },
    /// Every copy is NVIDIA's; `pick` is the first in the order searched.
    Ready { pick: PathBuf, source: Source, all: Vec<PathBuf> },
}

/// The decision on every copy NGX could load: one that is not NVIDIA's
/// refuses them all (NGX picks among them by rules of its own).
pub(crate) fn decide(found: &[Found]) -> Component {
    let Some(first) = found.first() else { return Component::Missing };
    if let Some(bad) = found.iter().find(|f| f.trust != Trust::Nvidia) {
        let why = match &bad.trust {
            Trust::Invalid(code) => format!("no valid signature (WinVerifyTrust {code:#x})"),
            Trust::Signer(name) => format!("signed by \"{name}\", not \"{SIGNER}\""),
            Trust::NoSigner => "its signer could not be read".to_owned(),
            Trust::Nvidia => unreachable!(),
        };
        return Component::Refused { path: bad.path.clone(), why };
    }
    Component::Ready { pick: first.path.clone(), source: first.source, all: found.iter().map(|f| f.path.clone()).collect() }
}

/// NVIDIA's update folders (`versions\<number>`), newest first, by number.
pub(crate) fn versions_newest_first<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut numbered: Vec<(u64, &str)> = names.into_iter().filter_map(|n| n.parse::<u64>().ok().map(|v| (v, n))).collect();
    numbered.sort_by(|a, b| b.0.cmp(&a.0));
    numbered.into_iter().map(|(_, n)| n).collect()
}

/// The newest of NVIDIA's update folders (`versions\<number>`), by number.
#[cfg(test)]
pub(crate) fn newest_version<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    versions_newest_first(names).into_iter().next()
}

/// Whether a file name is one of NGX's components (`nvngx_*.dll`): NGX
/// searches a folder it is given for every feature's, so each such file in
/// the folder Frame Warp adds must be NVIDIA's too.
pub(crate) fn ngx_named(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with("nvngx") && n.ends_with(".dll")
}

/// The same file, by its name as Windows compares names.
fn same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

fn program_folder() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// NVIDIA's update folder for the component.
fn update_folder() -> PathBuf {
    let data = std::env::var_os("ProgramData").map_or_else(|| PathBuf::from(r"C:\ProgramData"), PathBuf::from);
    data.join(r"NVIDIA\NGX\models\latewarp")
}

/// The files of every update NVIDIA's service put down (`versions\<n>\files`),
/// the newest version's first: NGX picks among them by rules of its own, so
/// all are checked.
fn update_files() -> Vec<PathBuf> {
    let versions = update_folder().join("versions");
    let Ok(entries) = std::fs::read_dir(&versions) else { return Vec::new() };
    let names: Vec<String> =
        entries.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    let mut out = Vec::new();
    for version in versions_newest_first(names.iter().map(String::as_str)) {
        let Ok(files) = std::fs::read_dir(versions.join(version).join("files")) else { continue };
        let mut these: Vec<PathBuf> = files
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("bin") || x.eq_ignore_ascii_case("dll"))
            })
            .collect();
        these.sort();
        out.extend(these);
    }
    out
}

/// Streamline's plugins (`sl.*.dll`) in `folder`: a folder given to NGX is
/// also in Streamline's list of plugins.
fn streamline_neighbours(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let named = |p: &PathBuf| p.file_name().is_some_and(|n| streamline_named(&n.to_string_lossy()));
    let mut out: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file() && named(p)).collect();
    out.sort();
    out
}

fn streamline_named(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("sl.") && name.ends_with(".dll")
}

/// The NGX components (`nvngx_*.dll`) in `folder`, other than Frame Warp's.
fn ngx_neighbours(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.file_name().is_some_and(|n| {
                    let n = n.to_string_lossy();
                    ngx_named(&n) && !n.eq_ignore_ascii_case(FILE)
                })
        })
        .collect();
    out.sort();
    out
}

/// Every place a copy may be, in the order a copy is picked.
fn places() -> Vec<(PathBuf, Source)> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let mut places = Vec::new();
    if let Some(p) = var("LARP_LATEWARP_PATH") {
        let file = if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("dll")) { p } else { p.join(FILE) };
        places.push((file, Source::Pointed));
    }
    if let Some(folder) = &crate::ngxfiles::picked().folder {
        places.push((folder.join(FILE), Source::Dlss));
    }
    for name in ["LARP_DLSS_PATH", "LARP_DLSS_SR_PATH", "LARP_DLSS_FG_PATH", "LARP_DLSS_RR_PATH"] {
        if let Some(folder) = var(name) {
            places.push((folder.join(FILE), Source::Dlss));
        }
    }
    let program = program_folder();
    match var("LARP_STREAMLINE_DIR") {
        Some(folder) => places.push((folder.join(FILE), Source::Streamline)),
        None => {
            if let Some(p) = &program {
                places.push((p.join("streamline").join(FILE), Source::Streamline));
            }
        }
    }
    if let Some(p) = &program {
        places.push((p.join(FILE), Source::Program));
        places.push((p.join("dlss").join(FILE), Source::Dlss));
    }
    places.extend(update_files().into_iter().map(|f| (f, Source::Update)));
    // Each file once, where it is first named.
    let mut out: Vec<(PathBuf, Source)> = Vec::new();
    for (path, source) in places {
        if path.is_file() && !out.iter().any(|(p, _)| same_file(p, &path)) {
            out.push((path, source));
        }
    }
    out
}

/// UTF-16, terminated.
fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// `WinVerifyTrust`'s code for `path`, and the simple name of the
/// certificate that signed it.
fn signature(path: &Path) -> (u32, Option<String>) {
    use windows_sys::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
    use windows_sys::Win32::Security::WinTrust::*;
    let file = wide(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: file.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: filled structures that live through the calls below.
    let code = unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) } as u32;
    let mut signer = None;
    if code == 0 {
        // SAFETY: the state the verification left open; each pointer is
        // checked before it is read through, and all of it lives until the
        // state is closed below.
        unsafe {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            let leaf = if provider.is_null() {
                std::ptr::null_mut()
            } else {
                WTHelperGetProvSignerFromChain(provider, 0, 0, 0)
            };
            if !leaf.is_null() && (*leaf).csCertChain > 0 && !(*leaf).pasCertChain.is_null() {
                let cert = (*(*leaf).pasCertChain).pCert;
                if !cert.is_null() {
                    let mut name = [0u16; 256];
                    let n = CertGetNameStringW(
                        cert,
                        CERT_NAME_SIMPLE_DISPLAY_TYPE,
                        0,
                        std::ptr::null(),
                        name.as_mut_ptr(),
                        name.len() as u32,
                    ) as usize;
                    if n > 1 {
                        signer = Some(String::from_utf16_lossy(&name[..n - 1]));
                    }
                }
            }
        }
    }
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    // SAFETY: as above; closes the state the first call opened.
    unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    (code, signer)
}

/// A file's version, `a.b.c.d`.
pub(crate) fn version(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let file = wide(path);
    let mut handle = 0;
    // SAFETY: a terminated path.
    let size = unsafe { GetFileVersionInfoSizeW(file.as_ptr(), &mut handle) };
    if size == 0 {
        return None;
    }
    let mut block = vec![0u8; size as usize];
    // SAFETY: a buffer of `size` bytes.
    if unsafe { GetFileVersionInfoW(file.as_ptr(), 0, size, block.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let mut fixed: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let root = [u16::from(b'\\'), 0];
    // SAFETY: the block just read; the result points into it.
    if unsafe { VerQueryValueW(block.as_ptr().cast(), root.as_ptr(), &mut fixed, &mut len) } == 0
        || fixed.is_null()
        || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
    {
        return None;
    }
    // SAFETY: a VS_FIXEDFILEINFO inside `block`, read unaligned.
    let info = unsafe { fixed.cast::<VS_FIXEDFILEINFO>().read_unaligned() };
    Some(format!(
        "{}.{}.{}.{}",
        info.dwFileVersionMS >> 16,
        info.dwFileVersionMS & 0xFFFF,
        info.dwFileVersionLS >> 16,
        info.dwFileVersionLS & 0xFFFF
    ))
}

/// Whether `folder` may be given to NGX for its `file` (DLSS 5's model,
/// `crate::nr_final`): the file is there, and every NGX component of the
/// folder, Frame Warp's and Streamline's plugins too, has NVIDIA's valid
/// signature. Only read.
pub(crate) fn nvidia_folder(folder: &Path, file: &str) -> Result<(), String> {
    if !folder.join(file).is_file() {
        return Err(format!("no {file} in {}", folder.display()));
    }
    let found: Vec<Found> = ngx_neighbours(folder)
        .into_iter()
        .chain(streamline_neighbours(folder))
        .chain(Some(folder.join(FILE)).filter(|f| f.is_file()))
        .map(|path| Found { trust: check(&path), path, source: Source::Pointed })
        .collect();
    match decide(&found) {
        Component::Ready { .. } => Ok(()),
        Component::Refused { path, why } => Err(format!("{}: {why}", path.display())),
        Component::Missing => Err(format!("no {file} in {}", folder.display())),
    }
}

fn check(path: &Path) -> Trust {
    let (code, signer) = signature(path);
    judge(code, signer.as_deref())
}

/// The component, looked for and checked once in the run.
fn component() -> &'static Component {
    static FOUND: OnceLock<Component> = OnceLock::new();
    FOUND.get_or_init(|| {
        let found: Vec<Found> =
            places().into_iter().map(|(path, source)| Found { trust: check(&path), path, source }).collect();
        let decided = decide(&found);
        match &decided {
            Component::Missing => tracing::info!(
                target: "larp_gpu::host",
                update_folder = %update_folder().display(),
                "Frame Warp (Reflex 2): NVIDIA's component ({FILE}) is nowhere (LARP_LATEWARP_PATH, the DLSS and \
                 Streamline folders, the program's folder, NVIDIA's update folder)"
            ),
            Component::Refused { path, why } => tracing::warn!(
                target: "larp_gpu::host",
                path = %path.display(),
                "Frame Warp (Reflex 2): a copy of the component is refused: {why}; nothing is loaded"
            ),
            Component::Ready { pick, source, all } => tracing::info!(
                target: "larp_gpu::host",
                pick = %pick.display(),
                from = source.name(),
                copies = all.len(),
                "Frame Warp (Reflex 2): every copy of NVIDIA's component found is signed by {SIGNER}"
            ),
        }
        decided
    })
}

/// The folder to add to NGX's search at its init: the component's where it
/// is ready and in a folder NGX would not search by itself (the one
/// `LARP_LATEWARP_PATH` names, a component's DLSS folder, Streamline's).
/// Looked for only where Frame Warp is asked for at the start or the
/// variable is set: otherwise nothing is read.
pub(crate) fn ngx_folder() -> Option<PathBuf> {
    if !asked() && std::env::var_os("LARP_LATEWARP_PATH").is_none() {
        return None;
    }
    let Component::Ready { pick, source, .. } = component() else { return None };
    let folder = pick.parent()?.to_path_buf();
    let searched = crate::ngxfiles::picked().folder.as_ref().is_some_and(|f| same_file(f, &folder))
        || program_folder().is_some_and(|p| same_file(&p, &folder));
    if *source == Source::Update || searched {
        return None;
    }
    // NGX searches a folder it is given for every feature: the folder is
    // given only where every other NGX component in it is NVIDIA's too.
    let neighbours: Vec<Found> =
        ngx_neighbours(&folder).into_iter().map(|path| Found { trust: check(&path), path, source: *source }).collect();
    if let Component::Refused { path, why } = decide(&neighbours) {
        refuse(format!(
            "{} lies in the folder that would be given to NGX ({}) and {why}; the folder is not given",
            path.display(),
            folder.display()
        ));
        return None;
    }
    Some(folder)
}

/// NVIDIA's update service asked for the component, once in the run: what it
/// answered (`Ok`: NGX took the request; the copy is there at a later start).
static UPDATE: OnceLock<Result<(), String>> = OnceLock::new();

/// Asks the update service on a thread of its own, once (never on the
/// present's thread: NGX's call may take its time).
fn ask_update_once() {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if !STARTED.swap(true, Relaxed) {
        let spawned = std::thread::Builder::new().name("frame warp: NGX update".into()).spawn(|| {
            let _ = ask_update();
        });
        if let Err(e) = spawned {
            tracing::warn!(target: "larp_gpu::host", error = %e, "Frame Warp (Reflex 2): the update request's thread did not start");
        }
    }
}

fn ask_update() -> &'static Result<(), String> {
    UPDATE.get_or_init(|| {
        let answer = crate::dlss::update_feature(FEATURE);
        match &answer {
            Ok(()) => tracing::info!(
                target: "larp_gpu::host",
                folder = %update_folder().display(),
                "Frame Warp (Reflex 2): the driver was asked to download NVIDIA's component (NGX update of feature {FEATURE}); it is used once it is there, at a later start"
            ),
            Err(why) => tracing::warn!(
                target: "larp_gpu::host",
                "Frame Warp (Reflex 2): the driver could not be asked for NVIDIA's component: {why}"
            ),
        }
        answer
    })
}

/// The modules loaded in the process, by path.
fn modules() -> Vec<PathBuf> {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows_sys::Win32::System::ProcessStatus::EnumProcessModules;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut handles: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0u32;
    loop {
        let bytes = (handles.len() * size_of::<HMODULE>()) as u32;
        // SAFETY: this process and a buffer of `bytes` bytes.
        if unsafe { EnumProcessModules(GetCurrentProcess(), handles.as_mut_ptr(), bytes, &mut needed) } == 0 {
            return Vec::new();
        }
        if needed <= bytes {
            break;
        }
        handles.resize(needed as usize / size_of::<HMODULE>() + 16, std::ptr::null_mut());
    }
    handles.truncate(needed as usize / size_of::<HMODULE>());
    handles
        .into_iter()
        .filter_map(|h| {
            let mut name = [0u16; 1024];
            // SAFETY: a module of this process and a buffer of its length.
            let n = unsafe { GetModuleFileNameW(h, name.as_mut_ptr(), name.len() as u32) } as usize;
            (n > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..n])))
        })
        .collect()
}

/// Of the modules loaded now, those that are the component: any named for
/// it, any that is one of the copies found, and any new since `before`
/// outside Windows' own folder (whose files, the driver's among them, are
/// signed by catalog: the system's loader checks those).
fn loaded_component(before: &[PathBuf], copies: &[PathBuf]) -> Vec<PathBuf> {
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from);
    modules()
        .into_iter()
        .filter(|m| {
            let named = m.file_name().is_some_and(|n| n.to_string_lossy().to_ascii_lowercase().contains("latewarp"));
            let new = !before.iter().any(|b| same_file(b, m)) && !windows.as_ref().is_some_and(|w| under(m, w));
            named || new || copies.iter().any(|c| same_file(c, m))
        })
        .collect()
}

/// Whether `path` lies in `folder`, by name as Windows compares names.
pub(crate) fn under(path: &Path, folder: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_start_matches(r"\\?\").replace('/', "\\").to_ascii_lowercase();
    let (p, f) = (norm(path), norm(folder));
    let f = f.trim_end_matches('\\');
    p.len() > f.len() && p.starts_with(f) && p.as_bytes()[f.len()] == b'\\'
}

// ---------------------------------------------------------------------------
// The mouse's motion and the frame it is newer than.
// ---------------------------------------------------------------------------

/// The mouse motion taken by the title's ticks, in counts, and the total
/// after each tick, by the tick's Reflex frame number (the last few).
struct Look {
    taken: [i64; 2],
    ticks: VecDeque<(u64, [i64; 2])>,
}

static LOOK: Mutex<Look> = Mutex::new(Look { taken: [0, 0], ticks: VecDeque::new() });
/// Ticks kept.
const TICKS: usize = 32;
/// Radians of heading and pitch a count turns the camera, as the native
/// mouse camera last applied them (f32 bits; 0: not known yet).
static SCALE: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

/// What reads the motion no tick has taken yet, and whether the mouse's look
/// is held (a menu, a pause, the weapon wheel: no warp).
struct Input {
    pending: fn() -> (i32, i32),
    held: fn() -> bool,
}

static INPUT: OnceLock<Input> = OnceLock::new();

/// Sets the readers of the mouse (`larp_hle`'s native mouse camera).
pub fn set_input(pending: fn() -> (i32, i32), held: fn() -> bool) {
    let _ = INPUT.set(Input { pending, held });
}

/// A total after a tick: the tick's entry, made or brought up to date.
fn note_tick(ticks: &mut VecDeque<(u64, [i64; 2])>, tick: u64, total: [i64; 2]) {
    match ticks.back_mut() {
        Some((last, at)) if *last == tick => *at = total,
        _ => {
            ticks.push_back((tick, total));
            while ticks.len() > TICKS {
                ticks.pop_front();
            }
        }
    }
}

/// The title's tick took `dx`, `dy` counts of mouse motion (zero too: the
/// tick's entry is what pairs it with its frame).
pub fn mouse_taken(dx: i32, dy: i32) {
    if !asked() {
        return;
    }
    let tick = crate::reflex::tick_now();
    let mut look = held(&LOOK);
    look.taken[0] += i64::from(dx);
    look.taken[1] += i64::from(dy);
    if tick != 0 {
        let total = look.taken;
        note_tick(&mut look.ticks, tick, total);
    }
}

/// The native mouse camera's radians of heading and pitch a count (with the
/// sensitivity, the title's zoom and the inversion in).
pub fn look_scale(heading: f32, pitch: f32) {
    if !asked() || !heading.is_finite() || !pitch.is_finite() {
        return;
    }
    SCALE[0].store(heading.to_bits(), Relaxed);
    SCALE[1].store(pitch.to_bits(), Relaxed);
}

/// The counts newer than the frame of `tick`: the total now, plus what no
/// tick has taken yet, less the total after that tick. `None` without an
/// entry for the tick.
pub(crate) fn newer(ticks: &VecDeque<(u64, [i64; 2])>, tick: u64, taken: [i64; 2], pending: (i32, i32)) -> Option<[i64; 2]> {
    let (_, base) = ticks.iter().rev().find(|(t, _)| *t == tick)?;
    Some([taken[0] - base[0] + i64::from(pending.0), taken[1] - base[1] + i64::from(pending.1)])
}

/// The turn, heading and pitch in radians, of `counts` at `scale`, bounded
/// to `most` radians as a whole (its direction kept); `None` where it is
/// too small to show or not a number.
pub(crate) fn turn(counts: [i64; 2], scale: [f32; 2], most: f64) -> Option<[f64; 2]> {
    let heading = counts[0] as f64 * f64::from(scale[0]);
    let pitch = counts[1] as f64 * f64::from(scale[1]);
    let size = heading.hypot(pitch);
    if !size.is_finite() || size < LEAST_TURN || !(most > 0.0) {
        return None;
    }
    let k = if size > most { most / size } else { 1.0 };
    Some([heading * k, pitch * k])
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `v` turned by `angle` about the unit axis `k` (right-handed).
fn rotate(v: [f64; 3], k: [f64; 3], angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    let cross = [k[1] * v[2] - k[2] * v[1], k[2] * v[0] - k[0] * v[2], k[0] * v[1] - k[1] * v[0]];
    let d = dot(k, v) * (1.0 - c);
    [0, 1, 2].map(|i| v[i] * c + cross[i] * s + k[i] * d)
}

/// The world-to-camera matrix of the camera `to_world` (rows right, up, back
/// and position; vectors are rows) turned by `heading` about the world's up
/// (Z: the title's heading) and then by `pitch` about its own right axis,
/// where it stands.
pub(crate) fn turned(to_world: &M4, heading: f64, pitch: f64) -> M4 {
    let axis = |i: usize| [to_world[i][0], to_world[i][1], to_world[i][2]];
    let up_world = [0.0, 0.0, 1.0];
    let right = rotate(axis(0), up_world, heading);
    let up = rotate(axis(1), up_world, heading);
    let back = rotate(axis(2), up_world, heading);
    let up = rotate(up, right, pitch);
    let back = rotate(back, right, pitch);
    let at = axis(3);
    [
        [right[0], up[0], back[0], 0.0],
        [right[1], up[1], back[1], 0.0],
        [right[2], up[2], back[2], 0.0],
        [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
    ]
}

/// A matrix as NGX reads it: sixteen floats, row after row.
fn flat(m: &M4) -> [f32; 16] {
    let mut out = [0.0; 16];
    for (i, v) in m.iter().flatten().enumerate() {
        out[i] = *v as f32;
    }
    out
}

/// The bound of a turn, in radians (`LARP_FRAME_WARP_MAX_DEG`, 0.1 to 10).
fn most_turn() -> f64 {
    static MOST: OnceLock<f64> = OnceLock::new();
    *MOST.get_or_init(|| {
        std::env::var("LARP_FRAME_WARP_MAX_DEG")
            .ok()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|d| d.is_finite())
            .map_or(MOST_DEGREES, |d| d.clamp(0.1, 10.0))
            .to_radians()
    })
}

/// Whether the component is given the picture with the interface beside the
/// one without (`LARP_FRAME_WARP_UI=backbuffer`, the default), or the whole
/// picture as the one to warp (`none`: the interface warps with it).
fn interface_apart() -> bool {
    static APART: OnceLock<bool> = OnceLock::new();
    *APART.get_or_init(|| !std::env::var("LARP_FRAME_WARP_UI").is_ok_and(|v| v.trim().eq_ignore_ascii_case("none")))
}

// ---------------------------------------------------------------------------
// A frame's inputs and the warp at its present.
// ---------------------------------------------------------------------------

/// What a present of the title needs of its frame to warp it.
pub(crate) struct Frame {
    /// Our copy of the frame's depth, at rest in NON_PIXEL_SHADER_RESOURCE.
    pub(crate) depth: ID3D12Resource,
    /// What keeps the copies alive until the list that reads them has run.
    pub(crate) keep: Box<dyn std::any::Any + Send>,
    /// The part of the depth the frame renders.
    pub(crate) depth_size: [u32; 2],
    pub(crate) depth_inverted: bool,
    pub(crate) reset: bool,
    /// The frame's camera: camera to world, world to camera, camera to clip.
    pub(crate) to_world: M4,
    pub(crate) from_world: M4,
    pub(crate) to_clip: M4,
    /// The colour without the interface, ours, at rest in COPY_DEST.
    pub(crate) hudless: Option<ID3D12Resource>,
}

/// The inputs of the frame about to be presented (`crate::dlssfg::present`
/// leaves them here where frame generation is off).
static OFFERED: Mutex<Option<Frame>> = Mutex::new(None);

pub(crate) fn offer(frame: Frame) {
    *held(&OFFERED) = Some(frame);
}

/// The inputs offered for this present, taken (none left for a later one).
pub(crate) fn take_frame() -> Option<Frame> {
    if !asked() {
        return None;
    }
    held(&OFFERED).take()
}

/// NGX's feature and our two textures.
struct Warp {
    params: *mut Params,
    handle: *mut c_void,
    /// The size the feature was made for.
    made_for: [u32; 2],
    frame: u32,
    /// The four matrices the evaluation reads by pointer.
    matrices: Box<[[f32; 16]; 4]>,
    /// The warped picture (UNORDERED_ACCESS capable, at rest in
    /// COPY_SOURCE) and the picture as presented (at rest in COPY_DEST),
    /// with their size and format.
    textures: Option<([u32; 2], DXGI_FORMAT, ID3D12Resource, ID3D12Resource)>,
}

// SAFETY: NGX's pointers are used under `WARP`'s lock and `crate::dlss::lock`.
unsafe impl Send for Warp {}

static WARP: Mutex<Option<Warp>> = Mutex::new(None);

impl Warp {
    fn new() -> Option<Warp> {
        let ngx = crate::dlss::ngx()?;
        let _ngx = crate::dlss::lock();
        let mut params = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        let result = unsafe { (ngx.allocate)(&mut params) };
        if !succeeded(result) || params.is_null() {
            refuse(format!("NGX gave no parameter map ({result:#x})"));
            return None;
        }
        Some(Warp {
            params,
            handle: std::ptr::null_mut(),
            made_for: [0, 0],
            frame: 0,
            matrices: Box::new([[0.0; 16]; 4]),
            textures: None,
        })
    }

    fn release(&mut self) {
        if !self.handle.is_null()
            && let Some(ngx) = crate::dlss::ngx()
        {
            let _ngx = crate::dlss::lock();
            // SAFETY: a feature of ours, no list that names it still to run
            // (the callers wait for the card).
            unsafe { (ngx.release)(self.handle) };
        }
        self.handle = std::ptr::null_mut();
        self.made_for = [0, 0];
    }

    /// Our two textures for pictures of `size` and `format`.
    fn textures(&mut self, size: [u32; 2], format: DXGI_FORMAT) -> Option<(ID3D12Resource, ID3D12Resource)> {
        if let Some((s, f, out, shown)) = &self.textures
            && *s == size
            && *f == format
        {
            return Some((out.clone(), shown.clone()));
        }
        self.textures = None;
        let mut desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let out = crate::dlssfg::texture(&desc, D3D12_RESOURCE_STATE_COPY_SOURCE)?;
        desc.Flags = D3D12_RESOURCE_FLAG_NONE;
        let shown = crate::dlssfg::texture(&desc, D3D12_RESOURCE_STATE_COPY_DEST)?;
        self.textures = Some((size, format, out.clone(), shown.clone()));
        Some((out, shown))
    }

    /// The feature for pictures of `size`, made on `list` if it is not.
    fn feature(&mut self, list: &ID3D12GraphicsCommandList, size: [u32; 2]) -> bool {
        if !self.handle.is_null() && self.made_for == size {
            return true;
        }
        self.release();
        let Component::Ready { pick, source, all } = component() else { return false };
        let Some(ngx) = crate::dlss::ngx() else { return false };
        let before = modules();
        let map = Map { params: self.params, layout: ngx.layout };
        let mut handle = std::ptr::null_mut();
        let result = {
            let _ngx = crate::dlss::lock();
            map.set_u32(c"Latewarp.Output.Width", size[0]);
            map.set_u32(c"Latewarp.Output.Height", size[1]);
            // SAFETY: an open list, the feature's number and a live map.
            unsafe { (ngx.create)(list.as_raw(), FEATURE, self.params, &mut handle) }
        };
        // Every module the creation brought in, and any copy of the
        // component loaded, is checked as the copies were before it.
        let loaded = loaded_component(&before, all);
        if let Some((path, trust)) = loaded.iter().map(|m| (m, check(m))).find(|(_, t)| *t != Trust::Nvidia) {
            if !handle.is_null() {
                self.handle = handle;
                self.release();
            }
            refuse(format!("{} came in with the feature and is not {SIGNER}'s ({trust:?})", path.display()));
            return false;
        }
        if !succeeded(result) || handle.is_null() {
            refuse(format!("NGX did not make feature {FEATURE} at {}x{} ({result:#x})", size[0], size[1]));
            return false;
        }
        self.handle = handle;
        self.made_for = size;
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            let running = loaded.iter().find(|m| all.iter().any(|c| same_file(c, m))).unwrap_or(pick);
            let (_, signer) = signature(running);
            tracing::info!(
                target: "larp_gpu::host",
                dll = %running.display(),
                version = version(running).as_deref().unwrap_or("unknown"),
                signer = signer.as_deref().unwrap_or("unknown"),
                from = source.name(),
                width = size[0],
                height = size[1],
                "Frame Warp (Reflex 2, experimental): ACTIVE, NVIDIA's component loaded and checked"
            );
            VERSION.get_or_init(|| version(running).unwrap_or_default());
        }
        true
    }

    /// Records the evaluation into `list`.
    #[allow(clippy::too_many_arguments)]
    fn evaluate(
        &mut self,
        list: &ID3D12GraphicsCommandList,
        to_warp: &ID3D12Resource,
        with_interface: Option<&ID3D12Resource>,
        depth: &ID3D12Resource,
        output: &ID3D12Resource,
        size: [u32; 2],
        frame: &Frame,
        target: &M4,
    ) -> u32 {
        let Some(ngx) = crate::dlss::ngx() else { return 0xBAD0_0000 };
        let map = Map { params: self.params, layout: ngx.layout };
        *self.matrices = [flat(target), flat(&frame.to_clip), flat(&frame.from_world), flat(&frame.to_clip)];
        self.frame = self.frame.wrapping_add(1);
        let _ngx = crate::dlss::lock();
        let none = std::ptr::null_mut();
        map.set_resource(c"Latewarp.HudlessColor", to_warp.as_raw());
        map.set_resource(c"Latewarp.Backbuffer", with_interface.map_or(none, |t| t.as_raw()));
        map.set_resource(c"Depth", depth.as_raw());
        map.set_resource(c"Output", output.as_raw());
        for name in [c"Latewarp.UIColorAlpha", c"MotionVectors", c"Latewarp.NoWarpMask", c"Latewarp.MatrixBuffer"] {
            map.set_resource(name, none);
        }
        let m = &self.matrices;
        map.set_pointer(c"Latewarp.WorldToViewMatrix", m[0].as_ptr().cast());
        map.set_pointer(c"Latewarp.ViewToClipMatrix", m[1].as_ptr().cast());
        map.set_pointer(c"Latewarp.PrevRenderedWorldToViewMatrix", m[2].as_ptr().cast());
        map.set_pointer(c"Latewarp.PrevRenderedViewToClipMatrix", m[3].as_ptr().cast());
        for (prefix, w, h) in [
            ("HudlessColor", size[0], size[1]),
            ("Output", size[0], size[1]),
            ("Depth", frame.depth_size[0], frame.depth_size[1]),
        ] {
            let name = |part: &str| std::ffi::CString::new(format!("Latewarp.{prefix}.Subrect.{part}")).unwrap_or_default();
            map.set_u32(&name("Base.X"), 0);
            map.set_u32(&name("Base.Y"), 0);
            map.set_u32(&name("Width"), w);
            map.set_u32(&name("Height"), h);
        }
        map.set_i32(c"Latewarp.DepthInverted", i32::from(frame.depth_inverted));
        map.set_i32(c"Latewarp.IsRenderedFrame", 0);
        map.set_u32(c"Latewarp.EvalFlags", 0);
        map.set_u32(c"Latewarp.UsePremultiplyUIAlpha", 0);
        map.set_u32(c"Latewarp.FrameID", self.frame);
        // SAFETY: an open list; the inputs in NON_PIXEL_SHADER_RESOURCE, the
        // output in UNORDERED_ACCESS; the matrices live in `self`.
        unsafe { (ngx.evaluate)(list.as_raw(), self.handle, self.params, std::ptr::null()) }
    }
}

impl Drop for Warp {
    fn drop(&mut self) {
        self.release();
        if let Some(ngx) = crate::dlss::ngx() {
            let _ngx = crate::dlss::lock();
            // SAFETY: a map from `allocate`.
            unsafe { (ngx.destroy)(self.params) };
        }
    }
}

/// The swap chain's buffers are made again (the card is idle): the feature
/// and our textures go, made again at the next warp.
pub(crate) fn before_resize() {
    if let Some(warp) = held(&WARP).as_mut() {
        warp.release();
        warp.textures = None;
    }
}

/// The running component's version, once it ran.
static VERSION: OnceLock<String> = OnceLock::new();

// Since the start: pictures warped; presents not warped because nothing
// newer than the frame turned the camera, for want of an input, or because
// the look was held.
static WARPED: AtomicU64 = AtomicU64::new(0);
static STILL: AtomicU64 = AtomicU64::new(0);
static WITHOUT: AtomicU64 = AtomicU64::new(0);
static LOOK_HELD: AtomicU64 = AtomicU64::new(0);

/// Why a present was not warped, counted, and said at most every ten seconds.
fn skipped(counter: &AtomicU64) -> Option<ID3D12Resource> {
    counter.fetch_add(1, Relaxed);
    line();
    None
}

fn line() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = held(&LAST);
    let now = Instant::now();
    if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(10)) {
        return;
    }
    *last = Some(now);
    tracing::debug!(
        warped = WARPED.load(Relaxed),
        no_turn = STILL.load(Relaxed),
        no_inputs = WITHOUT.load(Relaxed),
        look_held = LOOK_HELD.load(Relaxed),
        "Frame Warp (Reflex 2): presents since the start"
    );
}

/// At a present of `shown` (`size`, the swap chain's `format`), recorded into
/// `list` before the copy into the back buffer: the picture warped to the
/// camera as the newest mouse motion turned it, in a texture of ours left in
/// COPY_SOURCE for that copy; `None` to copy `shown` as it is. `shown` is in
/// a layout a copy reads.
pub(crate) fn record(
    list: &HostList,
    frame: Frame,
    shown: &ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
) -> Option<ID3D12Resource> {
    if gate_now().is_err() || REFUSED.get().is_some() {
        return None;
    }
    match component() {
        Component::Ready { .. } => {}
        Component::Missing => {
            ask_update_once();
            return None;
        }
        Component::Refused { path, why } => {
            refuse(format!("{}: {why}", path.display()));
            return None;
        }
    }
    let Some(input) = INPUT.get() else { return skipped(&WITHOUT) };
    if (input.held)() {
        return skipped(&LOOK_HELD);
    }
    let apart = interface_apart();
    if frame.reset || (apart && frame.hudless.is_none()) {
        return skipped(&WITHOUT);
    }
    let Some(tick) = crate::reflex::presenting_tick() else { return skipped(&WITHOUT) };
    let counts = {
        let look = held(&LOOK);
        newer(&look.ticks, tick, look.taken, (input.pending)())
    };
    let Some(counts) = counts else { return skipped(&WITHOUT) };
    let scale = [f32::from_bits(SCALE[0].load(Relaxed)), f32::from_bits(SCALE[1].load(Relaxed))];
    let Some([heading, pitch]) = turn(counts, scale, most_turn()) else { return skipped(&STILL) };
    let target = turned(&frame.to_world, heading, pitch);

    let mut slot = held(&WARP);
    if slot.is_none() {
        *slot = Warp::new();
    }
    let warp = slot.as_mut()?;
    let (output, picture) = warp.textures(size, format)?;
    if !warp.feature(&list.list, size) {
        return None;
    }
    let to_warp = if apart { frame.hudless.as_ref()? } else { &picture };
    let result;
    // SAFETY: an open list of ours; `shown` in a layout a copy reads (the
    // caller's bracket); ours in their states of rest, which they are left in.
    unsafe {
        let l = &list.list;
        l.CopyResource(&picture, shown);
        let mut before = vec![
            transition(&picture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
            transition(&output, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
        ];
        if let (true, Some(hudless)) = (apart, &frame.hudless) {
            before.push(transition(hudless, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
        }
        l.ResourceBarrier(&before);
        result =
            warp.evaluate(l, to_warp, apart.then_some(&picture), &frame.depth, &output, size, &frame, &target);
        let mut after = vec![
            transition(&picture, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&output, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE),
        ];
        if let (true, Some(hudless)) = (apart, &frame.hudless) {
            after.push(transition(hudless, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST));
        }
        l.ResourceBarrier(&after);
    }
    // What the list names, until it has run.
    list.hold(Box::new((frame.keep, frame.hudless.clone(), picture, output.clone(), frame.depth.clone())));
    if !succeeded(result) {
        refuse(format!("NGX's evaluation of feature {FEATURE} returned {result:#x}"));
        return None;
    }
    WARPED.fetch_add(1, Relaxed);
    line();
    Some(output)
}

/// For the settings menu: how Frame Warp stands now (empty while it is off).
pub fn status() -> String {
    use larp_core::i18n::{format, text};
    if !asked() {
        return String::new();
    }
    if let Some(why) = REFUSED.get() {
        return format("status.frame_warp_refused", &[why]);
    }
    match gate_now() {
        Ok(()) | Err(Held::Off) => {}
        Err(Held::NoNgx) => return text("status.frame_warp_no_ngx").to_owned(),
        Err(Held::FrameGeneration) => return text("status.frame_warp_fg").to_owned(),
        Err(Held::Streamline) => return text("status.frame_warp_streamline").to_owned(),
        Err(Held::NoReflex) => return text("status.frame_warp_no_reflex").to_owned(),
    }
    match component() {
        Component::Missing => match UPDATE.get() {
            Some(Ok(())) => text("status.frame_warp_missing_asked").to_owned(),
            Some(Err(why)) => format("status.frame_warp_missing_refused", &[why]),
            None => text("status.frame_warp_missing").to_owned(),
        },
        Component::Refused { why, .. } => format("status.frame_warp_refused", &[why]),
        Component::Ready { .. } => match VERSION.get() {
            Some(v) if WARPED.load(Relaxed) > 0 => format("status.frame_warp_active", &[v]),
            _ => text("status.frame_warp_waiting").to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(path: &str, source: Source, trust: Trust) -> Found {
        Found { path: PathBuf::from(path), source, trust }
    }

    #[test]
    fn the_switch_reads_off_on_and_default_as_off() {
        assert_eq!(word("off"), Some(false));
        assert_eq!(word("default"), Some(false));
        assert_eq!(word(" 0 "), Some(false));
        assert_eq!(word("ON"), Some(true));
        assert_eq!(word("1"), Some(true));
        assert_eq!(word("reflex2"), None);
    }

    #[test]
    fn only_a_valid_signature_by_nvidia_is_trusted() {
        assert_eq!(judge(0, Some("NVIDIA Corporation")), Trust::Nvidia);
        assert_eq!(judge(0, Some(" NVIDIA Corporation ")), Trust::Nvidia);
        // A bad signature whatever the name says.
        assert_eq!(judge(0x800B_0100, Some("NVIDIA Corporation")), Trust::Invalid(0x800B_0100));
        assert_eq!(judge(0x800B_0109, None), Trust::Invalid(0x800B_0109));
        // A valid signature by anyone else, or a name that only looks like it.
        assert_eq!(judge(0, Some("Evil NVIDIA Corporation")), Trust::Signer("Evil NVIDIA Corporation".into()));
        assert_eq!(judge(0, Some("nvidia corporation")), Trust::Signer("nvidia corporation".into()));
        assert_eq!(judge(0, Some("NVIDIA Corporation Ltd")), Trust::Signer("NVIDIA Corporation Ltd".into()));
        assert_eq!(judge(0, Some("")), Trust::NoSigner);
        assert_eq!(judge(0, None), Trust::NoSigner);
    }

    #[test]
    fn one_copy_that_is_not_nvidias_refuses_them_all() {
        assert_eq!(decide(&[]), Component::Missing);
        let good = found(r"C:\a\nvngx_latewarp.dll", Source::Pointed, Trust::Nvidia);
        let update = found(r"C:\ProgramData\NVIDIA\NGX\models\latewarp\versions\2\files\1.bin", Source::Update, Trust::Nvidia);
        match decide(&[good.clone(), update.clone()]) {
            Component::Ready { pick, source, all } => {
                assert_eq!(pick, good.path);
                assert_eq!(source, Source::Pointed);
                assert_eq!(all.len(), 2);
            }
            other => panic!("{other:?}"),
        }
        let unsigned = found(r"C:\game\nvngx_latewarp.dll", Source::Program, Trust::Invalid(0x800B_0100));
        match decide(&[good.clone(), unsigned.clone(), update.clone()]) {
            Component::Refused { path, why } => {
                assert_eq!(path, unsigned.path);
                assert!(why.contains("no valid signature"), "{why}");
            }
            other => panic!("{other:?}"),
        }
        let other = found(r"C:\x\nvngx_latewarp.dll", Source::Streamline, Trust::Signer("Someone".into()));
        assert!(matches!(decide(&[other]), Component::Refused { why, .. } if why.contains("Someone")));
        let nameless = found(r"C:\x\nvngx_latewarp.dll", Source::Dlss, Trust::NoSigner);
        assert!(matches!(decide(&[nameless]), Component::Refused { .. }));
    }

    #[test]
    fn the_newest_update_folder_goes_by_number() {
        assert_eq!(newest_version(["9", "10", "2"]), Some("10"));
        assert_eq!(newest_version(["20318480", "131356", "x"]), Some("20318480"));
        assert_eq!(newest_version(["tmp"]), None);
        assert_eq!(newest_version([]), None);
        // Every version is checked, the newest first.
        assert_eq!(versions_newest_first(["9", "tmp", "10", "2"]), vec!["10", "9", "2"]);
    }

    #[test]
    fn every_ngx_component_beside_the_folder_given_is_named() {
        assert!(ngx_named("nvngx_dlss.dll"));
        assert!(ngx_named("NVNGX_DLSSG.DLL"));
        assert!(ngx_named("nvngx_latewarp.dll"));
        assert!(!ngx_named("sl.interposer.dll"));
        assert!(!ngx_named("nvngx_dlss.dll.bak"));
        // One unsigned neighbour keeps the folder from NGX.
        let good = found(r"C:\w\nvngx_dlss.dll", Source::Pointed, Trust::Nvidia);
        let bad = found(r"C:\w\nvngx_dlssg.dll", Source::Pointed, Trust::Invalid(0x800B_0100));
        assert!(matches!(decide(&[good.clone()]), Component::Ready { .. }));
        assert!(matches!(decide(&[good, bad]), Component::Refused { path, .. } if path.ends_with("nvngx_dlssg.dll")));
    }

    #[test]
    fn the_gate_says_frame_generation_before_reflex() {
        assert_eq!(gate(false, true, false, false, true), Err(Held::Off));
        assert_eq!(gate(true, false, false, false, true), Err(Held::NoNgx));
        assert_eq!(gate(true, true, true, false, false), Err(Held::FrameGeneration));
        assert_eq!(gate(true, true, false, true, true), Err(Held::Streamline));
        assert_eq!(gate(true, true, false, false, false), Err(Held::NoReflex));
        assert_eq!(gate(true, true, false, false, true), Ok(()));
    }

    #[test]
    fn the_motion_newer_than_a_frame_is_counted_from_its_tick() {
        let mut ticks = VecDeque::new();
        note_tick(&mut ticks, 10, [5, 1]);
        note_tick(&mut ticks, 11, [7, 1]);
        // A second pull in the same tick brings its entry up to date.
        note_tick(&mut ticks, 11, [9, 2]);
        assert_eq!(ticks.len(), 2);
        assert_eq!(newer(&ticks, 10, [12, 2], (3, -1)), Some([10, 0]));
        assert_eq!(newer(&ticks, 11, [9, 2], (0, 0)), Some([0, 0]));
        assert_eq!(newer(&ticks, 9, [9, 2], (0, 0)), None);
        for t in 0..100 {
            note_tick(&mut ticks, 100 + t, [0, 0]);
        }
        assert_eq!(ticks.len(), TICKS);
        assert_eq!(newer(&ticks, 10, [0, 0], (0, 0)), None);
    }

    #[test]
    fn a_turn_is_bounded_as_a_whole_and_keeps_its_direction() {
        let most = 1.9f64.to_radians();
        assert_eq!(turn([0, 0], [0.001, 0.001], most), None);
        assert_eq!(turn([10, 10], [0.0, 0.0], most), None);
        assert_eq!(turn([10, 0], [f32::NAN, 0.001], most), None);
        let [h, p] = turn([10, -5], [0.001, 0.001], most).unwrap();
        assert!((h - 0.01).abs() < 1e-9 && (p + 0.005).abs() < 1e-9);
        let [h, p] = turn([1000, -500], [0.001, 0.001], most).unwrap();
        assert!((h.hypot(p) - most).abs() < 1e-9);
        assert!((h + 2.0 * p).abs() < 1e-9);
    }

    fn camera() -> M4 {
        // Looking along +Y (back is -Y), up +Z, standing at (1, 2, 3).
        [[1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, -1.0, 0.0, 0.0], [1.0, 2.0, 3.0, 1.0]]
    }

    /// A point of the world in the camera's space.
    fn into(from_world: &M4, p: [f64; 3]) -> [f64; 3] {
        [0, 1, 2].map(|j| p[0] * from_world[0][j] + p[1] * from_world[1][j] + p[2] * from_world[2][j] + from_world[3][j])
    }

    #[test]
    fn no_turn_keeps_the_camera() {
        let m = turned(&camera(), 0.0, 0.0);
        // The camera's position goes to its origin, a point ahead down -Z.
        let o = into(&m, [1.0, 2.0, 3.0]);
        assert!(o.iter().all(|v| v.abs() < 1e-12));
        let ahead = into(&m, [1.0, 7.0, 3.0]);
        assert!((ahead[2] + 5.0).abs() < 1e-12 && ahead[0].abs() < 1e-12 && ahead[1].abs() < 1e-12);
    }

    #[test]
    fn heading_turns_about_the_world_up_and_pitch_raises_the_view() {
        // A quarter turn of heading (counter-clockwise from above): the
        // camera now looks along -X, so a point at -X is ahead.
        let m = turned(&camera(), std::f64::consts::FRAC_PI_2, 0.0);
        let ahead = into(&m, [-4.0, 2.0, 3.0]);
        assert!((ahead[2] + 5.0).abs() < 1e-9 && ahead[0].abs() < 1e-9 && ahead[1].abs() < 1e-9);
        // A small pitch up: a point straight ahead sinks below the centre.
        let m = turned(&camera(), 0.0, 0.05);
        let ahead = into(&m, [1.0, 12.0, 3.0]);
        assert!(ahead[1] < 0.0 && ahead[2] < 0.0);
        // The axes stay of length one and at right angles.
        let m = turned(&camera(), 0.3, -0.2);
        let col = |j: usize| [m[0][j], m[1][j], m[2][j]];
        for a in 0..3 {
            assert!((dot(col(a), col(a)) - 1.0).abs() < 1e-12);
            for b in a + 1..3 {
                assert!(dot(col(a), col(b)).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_path_is_under_its_folder_only() {
        let w = Path::new(r"C:\Windows");
        assert!(under(Path::new(r"C:\Windows\System32\d3d12.dll"), w));
        assert!(under(Path::new(r"c:/windows/system32/DriverStore/x.dll"), Path::new(r"C:\WINDOWS\")));
        assert!(!under(Path::new(r"C:\WindowsApps\x.dll"), w));
        assert!(!under(Path::new(r"C:\Windows"), w));
        assert!(!under(Path::new(r"X:\favela\nvngx_latewarp.dll"), w));
    }

    #[test]
    fn an_unsigned_file_is_not_trusted() {
        // The test program itself carries no signature.
        let me = std::env::current_exe().expect("the test program");
        assert!(matches!(check(&me), Trust::Invalid(_)));
        // A file of NVIDIA's update service, where this machine has one: the
        // same check passes it (the OTA files are signed PE files, `.bin`).
        let dlss = update_folder().with_file_name("dlss").join("versions");
        let sample = std::fs::read_dir(&dlss).ok().and_then(|versions| {
            versions.flatten().find_map(|v| {
                std::fs::read_dir(v.path().join("files")).ok()?.flatten().map(|f| f.path()).find(|p| p.is_file())
            })
        });
        if let Some(sample) = sample {
            assert_eq!(check(&sample), Trust::Nvidia, "{}", sample.display());
            assert!(version(&sample).is_some());
        }
    }

    #[test]
    fn streamlines_plugins_are_told_by_name() {
        assert!(["sl.dlss_nr.dll", "SL.Common.DLL"].iter().all(|n| streamline_named(n)));
        assert!(!["sl.txt", "slow.dll", "nvngx_dlss.dll", "sl.common.dll.bak"].iter().any(|n| streamline_named(n)));
    }

    #[test]
    fn off_takes_no_frame() {
        // Never asked in the tests: nothing is kept for a present.
        assert!(!asked());
        assert!(take_frame().is_none());
        mouse_taken(5, 5);
        assert_eq!(held(&LOOK).taken, [0, 0]);
    }
}
