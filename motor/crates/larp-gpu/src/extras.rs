// FAVELA (13/12): the two UNOFFICIAL community extras the launcher installs
// only at the player's request ("Extras não oficiais (por sua conta)"):
//
// - DLSS INT8 Accelerator 0.4.3-bugfix2 by sdli1995
//   (github.com/sdli1995/dlssg_for_sm86): DLSS on the INT8 units of RTX 20
//   and 30 cards, and its own DLSS frame generation there.
// - Universal MFG-Unlocker 1.7.3 by dashdogy (github.com/dashdogy/MFG-Unlocker):
//   DLSS frame generation on RTX 20, 30 and 40 cards.
//
// How they are loaded, their files and the SHA-256 of each, are from
// skuza-oss/vodka (GPL-3.0): 779af6e4 "feat(dlss): add DLSS Ray
// Reconstruction (PR #930) and RTX 20/30 INT8 acceleration (dlssg_sm86)" and
// main 18918459 (crates/larp-gpu/src/streamline.rs: `load_mfg_unlocker`,
// `load_dlss_int8`, `dlss_int8_modes`, `dlss_int8_ini`, `dlss_int8_fg`,
// `mfg_unlocker_loaded`; launcher/src-tauri/src/runtimes.rs: the packages;
// launcher/src-tauri/src/process.rs: `mfg_menu_marked_seen`). Neither is made
// by NVIDIA nor by FAVELA; neither comes with FAVELA.
//! The unofficial extras (DLSS INT8 Accelerator, Universal MFG-Unlocker):
//! loaded once, before the host device and Streamline, only when the
//! launcher asked for them and the card is of a generation they are for.
//!
//! - `LARP_DLSS_INT8=<mode>` with `LARP_DLSS_INT8_DIR=<folder>`: the INT8
//!   package's `dlssg_sm86.dll` (its `version.dll` under a private name, so
//!   Windows loads it only when asked), after `dlssg_sm86.ini` is written
//!   beside it. Modes as vodka's: `off`, `auto-precision` (`auto-int8`),
//!   `auto-performance` (`auto-perf`), `m-int8`, `m-perf`, `l-int8`, `l-perf`
//!   (and the `preset-*` spellings). RTX 20 and 30 only.
//! - `LARP_MFG_UNLOCKER=<path of MFGUnlocker.dll>`: the unlocker. RTX 20,
//!   30 and 40 only. While it is loaded the Streamline backend does not hold
//!   to the generated-frame count DLSS-G reports for the card (one on these
//!   cards): [`most_with_unlocker`], a count refused still stepped down
//!   (`crate::slfg`). `LARP_MFG_STREAMLINE_MOST=1` holds to the report.
//! - Both on an RTX 20/30: the two hook NGX and crash together, so the INT8
//!   package generates the frames (`[General] Enabled=1`) and the unlocker
//!   is not loaded; `LARP_DLSS_INT8_FG=1`/`0` overrides that (vodka's rule).
//!
//! An RTX 50 (or newer) has NVIDIA's own multi frame generation: both stay
//! off there, and on any other card outside an extra's stated support,
//! unless `LARP_EXTRAS_ANY_GPU=1`: the launcher sets it only after the
//! player confirmed, in its own dialog, that they want to try an extra on a
//! card its author does not support (FAVELA 14/12, the user's request: an
//! RTX 5090 Laptop). Then an NVIDIA card of any generation gets what was
//! asked, said under `larp_gpu::host` ("extras: <name> on a card outside
//! its support, by the player's choice"); a card that is not NVIDIA never
//! does. Every file is checked against its SHA-256 before anything is
//! loaded; a missing or changed file, or a load that fails, leaves the
//! official DLSS (and the frame generation the run picks without them, DLSS
//! or FSR) as they are, said on an `extras` line of the log.

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// The card's generation, as far as the extras care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Generation {
    /// Not NVIDIA, or an NVIDIA card without tensor cores (GTX, MX, Volta
    /// and older, datacenter parts).
    Other,
    /// Turing RTX (RTX 20, TITAN RTX, Quadro RTX).
    Rtx20,
    /// Ampere RTX (RTX 30, RTX A-series).
    Rtx30,
    /// Ada RTX (RTX 40, RTX Ada workstation cards).
    Rtx40,
    /// Blackwell and newer: NVIDIA's own multi frame generation.
    Rtx50OrNewer,
}

impl Generation {
    fn name(self) -> &'static str {
        match self {
            Generation::Other => "not an RTX 20/30/40",
            Generation::Rtx20 => "RTX 20",
            Generation::Rtx30 => "RTX 30",
            Generation::Rtx40 => "RTX 40",
            Generation::Rtx50OrNewer => "RTX 50 or newer",
        }
    }
}

/// The generation of the card with these PCI ids and this name (DXGI's
/// description): NVIDIA's device id ranges by architecture, and "RTX" in
/// the name for the three that need tensor cores (a GTX 16 or an MX shares
/// Turing's ids). Anything from 0x2900 on is Blackwell or newer.
pub(crate) fn generation(vendor: u32, device: u32, name: &str) -> Generation {
    if vendor != 0x10de {
        return Generation::Other;
    }
    if device >= 0x2900 {
        return Generation::Rtx50OrNewer;
    }
    let rtx = name.to_ascii_uppercase().contains("RTX");
    let architecture = match device {
        0x1e00..=0x1fff | 0x2180..=0x21ff => Generation::Rtx20,
        0x2200..=0x22ff | 0x2400..=0x25ff => Generation::Rtx30,
        0x2600..=0x28ff => Generation::Rtx40,
        _ => Generation::Other,
    };
    if rtx { architecture } else { Generation::Other }
}

/// The generation of the first hardware adapter (the one the host device is
/// made on), read once. `Other` when the system names no card.
pub(crate) fn card_generation() -> Generation {
    static G: std::sync::OnceLock<Generation> = std::sync::OnceLock::new();
    *G.get_or_init(|| {
        first_card().as_ref().map_or(Generation::Other, |(vendor, device, name)| generation(*vendor, *device, name))
    })
}

/// Whether that adapter is NVIDIA's, read once.
pub(crate) fn card_is_nvidia() -> bool {
    static N: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *N.get_or_init(|| first_card().is_some_and(|(vendor, _, _)| vendor == 0x10de))
}

/// Whether `LARP_DLSS_INT8` asks one of the INT8 package's modes (its
/// super resolution modes are M's and L's; `crate::ngxfiles`).
pub(crate) fn int8_asked() -> bool {
    matches!(Asked::from_env().int8, Some(Ok(_)))
}

/// The INT8 package is for these.
fn int8_for(g: Generation) -> bool {
    matches!(g, Generation::Rtx20 | Generation::Rtx30)
}

/// The unlocker is for these.
fn unlocker_for(g: Generation) -> bool {
    matches!(g, Generation::Rtx20 | Generation::Rtx30 | Generation::Rtx40)
}

/// The INT8 package's super resolution and ray reconstruction modes for a
/// `LARP_DLSS_INT8` value; `Ok(None)` off, `Err` not a mode (vodka's).
pub(crate) fn int8_modes(value: &str) -> Result<Option<(&'static str, &'static str)>, ()> {
    let modes = match value.trim().to_ascii_lowercase().as_str() {
        "off" => return Ok(None),
        "auto-precision" | "auto-int8" => ("Auto-INT8", "Mixed"),
        "auto-performance" | "auto-perf" => ("Auto-PERF", "Performance"),
        "m-int8" | "preset-m-precision" => ("M-INT8", "Mixed"),
        "m-perf" | "preset-m-performance" => ("M-PERF", "Performance"),
        "l-int8" | "preset-l-precision" => ("L-INT8", "Mixed"),
        "l-perf" | "preset-l-performance" => ("L-PERF", "Performance"),
        _ => return Err(()),
    };
    Ok(Some(modes))
}

/// `dlssg_sm86.ini`, the INT8 package's configuration (vodka's, our name
/// in the first line).
pub(crate) fn int8_ini(sr_mode: &str, rr_mode: &str, fg: bool) -> String {
    let enabled = u8::from(fg);
    format!(
        "; Written by FAVELA from LARP_DLSS_INT8 (as skuza-oss/vodka does)\n\
         [General]\nEnabled={enabled}\n\n\
         [SuperResolution]\nMode={sr_mode}\n\n\
         [RayReconstruction]\nMode={rr_mode}\n\n\
         [Logging]\nLevel=2\nDirectory=dlssg_sm86\\logs\n"
    )
}

/// The files of each package and their SHA-256 (vodka's runtimes.rs).
const INT8_FILES: &[(&str, &str)] = &[
    ("dlssg_sm86.dll", "898190fe1521027cd6b3a2a881a2558a993be7dbf9c94ec90c6128e36f634a56"),
    ("dlssg_sm86/backend/sm86_backend.dll", "2e73ff16db16cf75bd9aecfdbe918520c112db4595572602bab0be311e472fdb"),
    ("dlssg_sm86/kernels/fg_kernels.dll", "1b98a185873edefbfac0fbc2874b1da85289b84c963d340f87c7cc5e7eaff7b3"),
    ("dlssg_sm86/runtime/nvngx_dlssg.dll", "cadee1aa6db3907babdc3285da2aebc4553d92b89c38ba3eae8abd8bba1bea72"),
    ("dlssg_sm86/sr/nvngx_dlss.dll", "858ccff96360c3098db9264cd6f13d04a027e09b6ce7ad5bbc297570e824b4f2"),
    ("dlssg_sm86/sr/sr_kernels.dll", "da77fb2ee39137145545511b68a179c85942b32615ddc615dcc4807a9c48801c"),
    ("dlssg_sm86/rr/nvngx_dlssd.dll", "8be37e0da7a04852a84e45315f7d231ca59a3c3c71f6b4ea9680e883966b3cbf"),
    ("dlssg_sm86/rr/rr_kernels.dll", "66450c1e516c8341323adb95eb4b872b8165ee6bec0edc0c7919368c94d4cc7a"),
];
const UNLOCKER_FILE: (&str, &str) = ("MFGUnlocker.dll", "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c");

/// The most frames generated to one of the title's that the Streamline
/// backend asks for while the unlocker is loaded (4x; a count DLSS-G
/// refuses is stepped down).
const UNLOCKED_MOST: u32 = 3;

static UNLOCKER_LOADED: AtomicBool = AtomicBool::new(false);

/// Whether the unlocker was loaded.
pub(crate) fn unlocker_loaded() -> bool {
    UNLOCKER_LOADED.load(Relaxed)
}

/// The most frames DLSS-G is asked to generate to each of the title's, for
/// the most it `reported` for the card: with the unlocker loaded the report
/// (one on RTX 20/30/40) is not held to (vodka #198), unless
/// `LARP_MFG_STREAMLINE_MOST=1`.
pub(crate) fn most_with_unlocker(reported: u32) -> u32 {
    let hold = matches!(std::env::var("LARP_MFG_STREAMLINE_MOST").as_deref().map(str::trim), Ok("1"));
    unlocked_most(reported, unlocker_loaded() && !hold)
}

fn unlocked_most(reported: u32, unlocked: bool) -> u32 {
    if unlocked { reported.max(UNLOCKED_MOST) } else { reported }
}

/// What was asked of the extras, read from the environment.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    /// `LARP_DLSS_INT8`: `None` not set or off; `Some(Err(text))` not a mode.
    int8: Option<Result<(&'static str, &'static str), String>>,
    int8_dir: Option<PathBuf>,
    unlocker: Option<PathBuf>,
    /// `LARP_DLSS_INT8_FG`: `Some(true/false)` overrides who generates.
    int8_fg: Option<bool>,
    /// `LARP_EXTRAS_ANY_GPU=1`: the player confirmed, in the launcher, an
    /// extra on an NVIDIA card outside its stated support.
    any_gpu: bool,
}

impl Asked {
    fn from_env() -> Asked {
        let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
        let int8 = var("LARP_DLSS_INT8").and_then(|v| {
            let text = v.to_string_lossy().into_owned();
            match int8_modes(&text) {
                Ok(Some(modes)) => Some(Ok(modes)),
                Ok(None) => None,
                Err(()) => Some(Err(text)),
            }
        });
        let int8_fg = match std::env::var("LARP_DLSS_INT8_FG").as_deref().map(str::trim) {
            Ok("1") => Some(true),
            Ok("0") => Some(false),
            _ => None,
        };
        let any_gpu = matches!(std::env::var("LARP_EXTRAS_ANY_GPU").as_deref().map(str::trim), Ok("1"));
        Asked {
            int8,
            int8_dir: var("LARP_DLSS_INT8_DIR").map(PathBuf::from),
            unlocker: var("LARP_MFG_UNLOCKER").map(PathBuf::from),
            int8_fg,
            any_gpu,
        }
    }

    fn any(&self) -> bool {
        self.int8.is_some() || self.unlocker.is_some()
    }
}

/// What is done with what was asked on a card of generation `g`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Plan {
    /// The INT8 package with its modes and whether it generates the frames,
    /// or why not (`None`: not asked).
    int8: Option<Result<Int8, String>>,
    /// The unlocker, or why not (`None`: not asked).
    unlocker: Option<Result<Unlocker, String>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Int8 {
    dir: PathBuf,
    sr_mode: &'static str,
    rr_mode: &'static str,
    fg: bool,
    /// On a card outside its stated support, by the player's choice
    /// (`LARP_EXTRAS_ANY_GPU=1`).
    outside: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Unlocker {
    path: PathBuf,
    /// As [`Int8::outside`].
    outside: bool,
}

const ON_RTX50: &str = "this card has NVIDIA's own multi frame generation; the official DLSS is used (the launcher can \
                        turn it on anyway after the player confirms: LARP_EXTRAS_ANY_GPU=1)";

/// Whether an extra runs on generation `g` (of an NVIDIA card or not):
/// `Ok(false)` on the cards it is `made_for`, `Ok(true)` on another NVIDIA
/// card the player chose it for (`any_gpu`), else why not.
fn card_allows(made_for: bool, g: Generation, nvidia: bool, any_gpu: bool, only: &str) -> Result<bool, String> {
    if made_for {
        return Ok(false);
    }
    if any_gpu && nvidia {
        return Ok(true);
    }
    if !nvidia {
        return Err(format!("{only}, and this card is not NVIDIA's (LARP_EXTRAS_ANY_GPU does not change that)"));
    }
    if g == Generation::Rtx50OrNewer {
        return Err(ON_RTX50.to_owned());
    }
    Err(format!("{only}, this card is {} (LARP_EXTRAS_ANY_GPU=1 after the player confirms)", g.name()))
}

fn plan(asked: &Asked, g: Generation, nvidia: bool) -> Plan {
    let int8 = asked.int8.as_ref().map(|wanted| {
        let (sr_mode, rr_mode) = wanted.clone().map_err(|text| format!("LARP_DLSS_INT8={text:?} is not a mode"))?;
        let outside = card_allows(int8_for(g), g, nvidia, asked.any_gpu, "only for RTX 20 and 30")?;
        let dir = asked.int8_dir.clone().ok_or_else(|| "LARP_DLSS_INT8_DIR names no folder".to_owned())?;
        // vodka: with the unlocker asked too, the package generates the frames (the two crash together).
        let fg = asked.int8_fg.unwrap_or(asked.unlocker.is_some());
        Ok(Int8 { dir, sr_mode, rr_mode, fg, outside })
    });
    let int8_generates = matches!(&int8, Some(Ok(Int8 { fg: true, .. })));
    let unlocker = asked.unlocker.as_ref().map(|path| {
        let outside = card_allows(unlocker_for(g), g, nvidia, asked.any_gpu, "only for RTX 20, 30 and 40")?;
        if int8_generates {
            return Err("the DLSS INT8 Accelerator generates the frames (the two crash together; LARP_DLSS_INT8_FG)".to_owned());
        }
        Ok(Unlocker { path: path.clone(), outside })
    });
    Plan { int8, unlocker }
}

/// The proof line of an extra tried on a card outside its stated support
/// (`larp_gpu::host`, which the product's log filter shows).
fn say_outside(name: &str, card_text: &str) {
    println!("extras         {name} on a card outside its support, by the player's choice; {card_text}");
    tracing::info!(target: "larp_gpu::host", "extras: {name} on a card outside its support, by the player's choice; {card_text}");
}

/// Loads what was asked, once, before the host device is made (and before
/// Streamline, which `crate::host` sets up after this).
pub(crate) fn load() {
    static LOAD: Once = Once::new();
    LOAD.call_once(|| {
        let asked = Asked::from_env();
        if !asked.any() {
            return;
        }
        let card = first_card();
        let g = card.as_ref().map_or(Generation::Other, |(vendor, device, name)| generation(*vendor, *device, name));
        let card_text = card.as_ref().map_or_else(
            || "the card is not named by the system".to_owned(),
            |(vendor, device, name)| format!("{name} (vendor {vendor:#06x}, device {device:#06x}), {}", g.name()),
        );
        let nvidia = card.as_ref().is_some_and(|(vendor, _, _)| *vendor == 0x10de);
        let plan = plan(&asked, g, nvidia);
        if let Some(Ok(Int8 { outside: true, .. })) = &plan.int8 {
            say_outside("DLSS INT8 Accelerator", &card_text);
        }
        if let Some(Ok(Unlocker { outside: true, .. })) = &plan.unlocker {
            say_outside("MFG-Unlocker", &card_text);
        }
        match plan.int8 {
            None => {}
            Some(Err(why)) => say(&format!("DLSS INT8 Accelerator not used: {why}; {card_text}")),
            Some(Ok(int8)) => match load_int8(&int8) {
                Ok(()) => {
                    say(&format!(
                        "DLSS INT8 Accelerator (sdli1995/dlssg_for_sm86, unofficial) loaded: super resolution {}, ray \
                         reconstruction {}, its own frame generation {}; {card_text}",
                        int8.sr_mode,
                        int8.rr_mode,
                        if int8.fg { "on" } else { "off" }
                    ));
                }
                Err(why) => say(&format!("DLSS INT8 Accelerator not used: {why}; the official DLSS is used; {card_text}")),
            },
        }
        match plan.unlocker {
            None => {}
            Some(Err(why)) => say(&format!("MFG-Unlocker not used: {why}; {card_text}")),
            Some(Ok(unlocker)) => match load_unlocker(&unlocker.path) {
                Ok(()) => {
                    UNLOCKER_LOADED.store(true, Relaxed);
                    say(&format!(
                        "MFG-Unlocker (dashdogy/MFG-Unlocker, unofficial) loaded: DLSS frame generation unlocked on this \
                         card; {card_text}"
                    ));
                }
                Err(why) => say(&format!(
                    "MFG-Unlocker not used: {why}; frame generation is what the run picks without it (DLSS where the \
                     card has it, else FSR); {card_text}"
                )),
            },
        }
    });
}

/// The proof line: in the log's summary (stdout) and through tracing.
fn say(line: &str) {
    println!("extras         {line}");
    tracing::info!(target: "larp_gpu::host", "extras: {line}");
}

fn load_int8(int8: &Int8) -> Result<(), String> {
    let dir = std::path::absolute(&int8.dir).map_err(|e| format!("the folder {} is not usable ({e})", int8.dir.display()))?;
    check_files(&dir, INT8_FILES)?;
    let ini = dir.join("dlssg_sm86.ini");
    std::fs::write(&ini, int8_ini(int8.sr_mode, int8.rr_mode, int8.fg))
        .map_err(|e| format!("could not write {} ({e})", ini.display()))?;
    load_library(&dir.join(INT8_FILES[0].0))
}

fn load_unlocker(path: &Path) -> Result<(), String> {
    let path = std::path::absolute(path).map_err(|e| format!("the path {} is not usable ({e})", path.display()))?;
    if !path.file_name().is_some_and(|n| n.eq_ignore_ascii_case(UNLOCKER_FILE.0)) {
        return Err(format!("{} is not {}", path.display(), UNLOCKER_FILE.0));
    }
    let dir = path.parent().ok_or_else(|| format!("{} has no folder", path.display()))?.to_path_buf();
    check_files(&dir, &[UNLOCKER_FILE])?;
    // Its own menu is not opened over the game at the first start (vodka):
    // its settings file beside it and in the working folder, where present
    // or writable; the hotkey still opens it.
    for folder in [Some(dir.clone()), std::env::current_dir().ok()].into_iter().flatten() {
        mark_menu_seen(&folder.join(MENU_INI));
    }
    load_library(&path)
}

/// Each file there with its SHA-256; the first that is missing or changed
/// is said.
fn check_files(dir: &Path, files: &[(&str, &str)]) -> Result<(), String> {
    let started = std::time::Instant::now();
    for (name, sha) in files {
        let file = dir.join(name);
        if !file.is_file() {
            return Err(format!("{} is missing (install it again in the launcher)", file.display()));
        }
        match sha256_file(&file) {
            Some(actual) if actual.eq_ignore_ascii_case(sha) => {}
            Some(actual) => {
                return Err(format!("{} is not the known file (SHA-256 {actual}, expected {sha})", file.display()));
            }
            None => return Err(format!("{} could not be read", file.display())),
        }
    }
    tracing::info!(files = files.len(), ms = started.elapsed().as_millis() as u64, "extras: files checked against their SHA-256");
    Ok(())
}

#[cfg(windows)]
fn load_library(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    // SAFETY: a NUL-terminated absolute path of a file whose SHA-256 was
    // just checked; its own folder is searched for what it loads.
    let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
    if module.is_null() {
        Err(format!("Windows could not load {} ({})", path.display(), std::io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn load_library(path: &Path) -> Result<(), String> {
    Err(format!("{} is for Windows", path.display()))
}

/// A file's SHA-256 in lower-case hex (Windows' own CNG), read in pieces.
#[cfg(windows)]
fn sha256_file(path: &Path) -> Option<String> {
    use std::io::Read;
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
    };
    let mut file = std::fs::File::open(path).ok()?;
    let mut hash: BCRYPT_HASH_HANDLE = std::ptr::null_mut();
    // SAFETY: the SHA-256 pseudo-handle (Windows 10 and later), CNG keeps the
    // hash object itself.
    if unsafe { BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0) } != 0 {
        return None;
    }
    let mut buffer = vec![0u8; 1 << 20];
    let mut ok = true;
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                // SAFETY: `n` bytes of the buffer were read into.
                if unsafe { BCryptHashData(hash, buffer.as_ptr(), n as u32, 0) } != 0 {
                    ok = false;
                    break;
                }
            }
            Err(_) => {
                ok = false;
                break;
            }
        }
    }
    let mut digest = [0u8; 32];
    // SAFETY: a live hash handle and a 32-byte output for SHA-256.
    ok &= unsafe { BCryptFinishHash(hash, digest.as_mut_ptr(), 32, 0) } == 0;
    // SAFETY: the handle made above, destroyed once.
    unsafe { BCryptDestroyHash(hash) };
    ok.then(|| digest.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(not(windows))]
fn sha256_file(_: &Path) -> Option<String> {
    None
}

/// The first hardware adapter by high-performance preference: the one the
/// host device is made on (`crate::host::create_host_device` takes the
/// first that has enhanced barriers, which every RTX card has).
#[cfg(windows)]
fn first_card() -> Option<(u32, u32, String)> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1,
        IDXGIFactory6,
    };
    // SAFETY: plain DXGI queries that fill our structures.
    unsafe {
        let factory = CreateDXGIFactory2::<IDXGIFactory6>(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let mut index = 0;
        while let Ok(adapter) = factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(index, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) {
            index += 1;
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & (DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
                continue;
            }
            let end = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            return Some((desc.VendorId, desc.DeviceId, String::from_utf16_lossy(&desc.Description[..end]).trim().to_owned()));
        }
        None
    }
}

#[cfg(not(windows))]
fn first_card() -> Option<(u32, u32, String)> {
    None
}

/// The unlocker's overlay settings file.
const MENU_INI: &str = "RTX40MFG-UI.ini";

/// Writes `[Overlay] FirstLaunchMenuShown=1` into `ini` when it does not
/// say so already; a file that cannot be read as text is left alone, a
/// folder that cannot be written is only noted.
fn mark_menu_seen(ini: &Path) {
    let text = match std::fs::read_to_string(ini) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return,
    };
    if let Some(seen) = menu_marked_seen(&text)
        && let Err(e) = std::fs::write(ini, seen)
    {
        tracing::debug!(path = %ini.display(), error = %e, "extras: the MFG-Unlocker's settings file could not be written");
    }
}

/// `text` (an `RTX40MFG-UI.ini`) with `[Overlay] FirstLaunchMenuShown=1`, or
/// `None` when it says so already (vodka's `mfg_menu_marked_seen`).
pub(crate) fn menu_marked_seen(text: &str) -> Option<String> {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let mut section = String::new();
    let mut overlay_end = None;
    for (i, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            section = trimmed.to_ascii_lowercase();
            continue;
        }
        if section == "[overlay]" {
            overlay_end = Some(i + 1);
            if let Some((key, value)) = trimmed.split_once('=')
                && key.trim().eq_ignore_ascii_case("FirstLaunchMenuShown")
            {
                if value.trim() == "1" {
                    return None;
                }
                *line = "FirstLaunchMenuShown=1".to_owned();
                return Some(lines.join("\r\n") + "\r\n");
            }
        }
    }
    match overlay_end.or_else(|| lines.iter().position(|l| l.trim().eq_ignore_ascii_case("[overlay]")).map(|i| i + 1)) {
        Some(at) => lines.insert(at, "FirstLaunchMenuShown=1".to_owned()),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("[Overlay]".to_owned());
            lines.push("FirstLaunchMenuShown=1".to_owned());
        }
    }
    Some(lines.join("\r\n") + "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(int8: Option<&str>, unlocker: bool, fg: Option<bool>) -> Asked {
        Asked {
            int8: int8.and_then(|v| match int8_modes(v) {
                Ok(Some(m)) => Some(Ok(m)),
                Ok(None) => None,
                Err(()) => Some(Err(v.to_owned())),
            }),
            int8_dir: Some(PathBuf::from(r"C:\x\extras\dlss-int8")),
            unlocker: unlocker.then(|| PathBuf::from(r"C:\x\extras\mfg-unlocker\MFGUnlocker.dll")),
            int8_fg: fg,
            any_gpu: false,
        }
    }

    fn unlocker_ok() -> Unlocker {
        Unlocker { path: PathBuf::from(r"C:\x\extras\mfg-unlocker\MFGUnlocker.dll"), outside: false }
    }

    #[test]
    fn the_generation_comes_from_the_device_id_and_needs_rtx_in_the_name() {
        assert_eq!(generation(0x10de, 0x1e87, "NVIDIA GeForce RTX 2080"), Generation::Rtx20);
        assert_eq!(generation(0x10de, 0x1f08, "NVIDIA GeForce RTX 2060"), Generation::Rtx20);
        assert_eq!(generation(0x10de, 0x1e02, "NVIDIA TITAN RTX"), Generation::Rtx20);
        assert_eq!(generation(0x10de, 0x2182, "NVIDIA GeForce GTX 1660 Ti"), Generation::Other, "Turing without tensor cores");
        assert_eq!(generation(0x10de, 0x1f99, "NVIDIA GeForce MX450"), Generation::Other);
        assert_eq!(generation(0x10de, 0x2206, "NVIDIA GeForce RTX 3080"), Generation::Rtx30);
        assert_eq!(generation(0x10de, 0x2484, "NVIDIA GeForce RTX 3070"), Generation::Rtx30);
        assert_eq!(generation(0x10de, 0x25a2, "NVIDIA GeForce RTX 3050 Laptop GPU"), Generation::Rtx30);
        assert_eq!(generation(0x10de, 0x24b0, "NVIDIA RTX A4000"), Generation::Rtx30);
        assert_eq!(generation(0x10de, 0x2330, "NVIDIA H100 80GB HBM3"), Generation::Other, "Hopper");
        assert_eq!(generation(0x10de, 0x2684, "NVIDIA GeForce RTX 4090"), Generation::Rtx40);
        assert_eq!(generation(0x10de, 0x28a0, "NVIDIA GeForce RTX 4060 Laptop GPU"), Generation::Rtx40);
        assert_eq!(generation(0x10de, 0x2b85, "NVIDIA GeForce RTX 5090"), Generation::Rtx50OrNewer);
        assert_eq!(generation(0x10de, 0x2d19, "NVIDIA GeForce RTX 5060 Laptop GPU"), Generation::Rtx50OrNewer);
        assert_eq!(generation(0x10de, 0x1b80, "NVIDIA GeForce GTX 1080"), Generation::Other);
        assert_eq!(generation(0x1002, 0x744c, "AMD Radeon RX 7900 XTX"), Generation::Other);
    }

    #[test]
    fn int8_accepts_vodkas_modes_and_aliases() {
        for (names, modes) in [
            (["auto-precision", "auto-int8"], ("Auto-INT8", "Mixed")),
            (["auto-performance", "auto-perf"], ("Auto-PERF", "Performance")),
            (["m-int8", "preset-m-precision"], ("M-INT8", "Mixed")),
            (["m-perf", "preset-m-performance"], ("M-PERF", "Performance")),
            (["l-int8", "preset-l-precision"], ("L-INT8", "Mixed")),
            (["l-perf", "preset-l-performance"], ("L-PERF", "Performance")),
        ] {
            for name in names {
                assert_eq!(int8_modes(&name.to_ascii_uppercase()), Ok(Some(modes)));
            }
        }
        assert_eq!(int8_modes(" Off "), Ok(None));
        assert_eq!(int8_modes("enable"), Err(()));
    }

    #[test]
    fn the_int8_ini_sets_the_modes_and_who_generates() {
        let ini = int8_ini("L-PERF", "Performance", false);
        assert!(ini.contains("[General]\nEnabled=0\n\n[SuperResolution]\nMode=L-PERF\n\n[RayReconstruction]\nMode=Performance\n"), "{ini}");
        assert!(int8_ini("Auto-INT8", "Mixed", true).contains("[General]\nEnabled=1\n"));
    }

    #[test]
    fn on_an_rtx_50_both_stay_off() {
        let p = plan(&asked(Some("auto-precision"), true, None), Generation::Rtx50OrNewer, true);
        assert_eq!(p.int8, Some(Err(ON_RTX50.to_owned())));
        assert_eq!(p.unlocker, Some(Err(ON_RTX50.to_owned())));
    }

    #[test]
    fn the_players_choice_lets_each_run_on_any_nvidia_card_outside_its_support() {
        let mut a = asked(Some("auto-precision"), false, None);
        a.any_gpu = true;
        // An RTX 5090 Laptop (the user's card): the INT8 package alone.
        let p = plan(&a, Generation::Rtx50OrNewer, true);
        assert!(matches!(p.int8, Some(Ok(Int8 { outside: true, fg: false, sr_mode: "Auto-INT8", .. }))), "{p:?}");
        // The unlocker alone on an RTX 50 and on a GTX (NVIDIA, no tensor cores).
        let mut a = asked(None, true, None);
        a.any_gpu = true;
        for g in [Generation::Rtx50OrNewer, Generation::Other] {
            let p = plan(&a, g, true);
            assert_eq!(p.unlocker, Some(Ok(Unlocker { outside: true, ..unlocker_ok() })), "{g:?}");
        }
        // Both on an RTX 50: vodka's rule still holds, the package generates and the unlocker waits.
        let mut a = asked(Some("auto-performance"), true, None);
        a.any_gpu = true;
        let p = plan(&a, Generation::Rtx50OrNewer, true);
        assert!(matches!(p.int8, Some(Ok(Int8 { outside: true, fg: true, .. }))), "{p:?}");
        assert!(matches!(p.unlocker, Some(Err(ref why)) if why.contains("crash together")), "{p:?}");
        // On their own cards nothing is outside, the choice or not.
        let p = plan(&a, Generation::Rtx30, true);
        assert!(matches!(p.int8, Some(Ok(Int8 { outside: false, .. }))), "{p:?}");
        let mut a = asked(None, true, None);
        a.any_gpu = true;
        assert_eq!(plan(&a, Generation::Rtx40, true).unlocker, Some(Ok(unlocker_ok())));
    }

    #[test]
    fn a_card_that_is_not_nvidia_never_gets_them_even_by_choice() {
        let mut a = asked(Some("auto-precision"), true, Some(false));
        a.any_gpu = true;
        let p = plan(&a, Generation::Other, false);
        assert!(matches!(p.int8, Some(Err(ref why)) if why.contains("not NVIDIA's")), "{p:?}");
        assert!(matches!(p.unlocker, Some(Err(ref why)) if why.contains("not NVIDIA's")), "{p:?}");
    }

    #[test]
    fn without_the_choice_the_default_is_unchanged() {
        let a = asked(Some("auto-precision"), true, Some(false));
        assert!(!a.any_gpu);
        let p = plan(&a, Generation::Other, true);
        assert!(matches!(p.int8, Some(Err(ref why)) if why.contains("only for RTX 20 and 30")), "{p:?}");
        assert!(matches!(p.unlocker, Some(Err(ref why)) if why.contains("only for RTX 20, 30 and 40")), "{p:?}");
        let p = plan(&a, Generation::Rtx40, true);
        assert!(matches!(p.int8, Some(Err(_))) && p.unlocker == Some(Ok(unlocker_ok())), "{p:?}");
    }

    #[test]
    fn the_choice_is_read_only_as_exactly_one() {
        for (value, any) in [(Some("1"), true), (Some(" 1 "), true), (Some("0"), false), (Some("yes"), false), (None, false)] {
            // SAFETY: tests run with --test-threads=1 in this project, and nothing else reads this variable.
            unsafe {
                match value {
                    Some(v) => std::env::set_var("LARP_EXTRAS_ANY_GPU", v),
                    None => std::env::remove_var("LARP_EXTRAS_ANY_GPU"),
                }
            }
            assert_eq!(Asked::from_env().any_gpu, any, "{value:?}");
        }
        // SAFETY: as above.
        unsafe { std::env::remove_var("LARP_EXTRAS_ANY_GPU") };
    }

    #[test]
    fn on_an_rtx_40_only_the_unlocker() {
        let p = plan(&asked(Some("auto-precision"), true, None), Generation::Rtx40, true);
        assert!(matches!(p.int8, Some(Err(ref why)) if why.contains("only for RTX 20 and 30")), "{p:?}");
        assert_eq!(p.unlocker, Some(Ok(unlocker_ok())));
    }

    #[test]
    fn on_an_rtx_30_with_both_the_int8_package_generates_and_the_unlocker_waits() {
        let p = plan(&asked(Some("auto-performance"), true, None), Generation::Rtx30, true);
        assert!(matches!(p.int8, Some(Ok(Int8 { fg: true, sr_mode: "Auto-PERF", rr_mode: "Performance", .. }))), "{p:?}");
        assert!(matches!(p.unlocker, Some(Err(ref why)) if why.contains("crash together")), "{p:?}");
        let p = plan(&asked(Some("auto-performance"), true, Some(false)), Generation::Rtx20, true);
        assert!(matches!(p.int8, Some(Ok(Int8 { fg: false, .. }))) && matches!(p.unlocker, Some(Ok(_))), "LARP_DLSS_INT8_FG=0: {p:?}");
    }

    #[test]
    fn alone_each_runs_on_its_cards_and_nothing_elsewhere() {
        let p = plan(&asked(Some("auto-precision"), false, None), Generation::Rtx20, true);
        assert!(matches!(p.int8, Some(Ok(Int8 { fg: false, .. }))) && p.unlocker.is_none(), "{p:?}");
        let p = plan(&asked(None, true, None), Generation::Rtx30, true);
        assert!(p.int8.is_none() && matches!(p.unlocker, Some(Ok(_))), "{p:?}");
        let p = plan(&asked(Some("auto-precision"), true, None), Generation::Other, false);
        assert!(matches!(p.int8, Some(Err(_))) && matches!(p.unlocker, Some(Err(_))), "{p:?}");
        let p = plan(&asked(Some("off"), false, None), Generation::Rtx30, true);
        assert!(p.int8.is_none() && p.unlocker.is_none());
        let p = plan(&asked(Some("turbo"), false, None), Generation::Rtx30, true);
        assert!(matches!(p.int8, Some(Err(ref why)) if why.contains("not a mode")), "{p:?}");
    }

    #[test]
    fn the_unlocker_lifts_the_reported_most_only_while_loaded() {
        assert_eq!(unlocked_most(1, false), 1);
        assert_eq!(unlocked_most(1, true), UNLOCKED_MOST);
        assert_eq!(unlocked_most(5, true), 5, "never lowers a card's own most");
        assert_eq!(most_with_unlocker(1), 1, "not loaded in tests");
    }

    #[test]
    fn a_changed_or_missing_file_is_refused_before_anything_is_loaded() {
        let dir = std::env::temp_dir().join(format!("favela-extras-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let why = check_files(&dir, &[UNLOCKER_FILE]).unwrap_err();
        assert!(why.contains("is missing"), "{why}");
        std::fs::write(dir.join(UNLOCKER_FILE.0), b"not the unlocker").unwrap();
        let why = check_files(&dir, &[UNLOCKER_FILE]).unwrap_err();
        assert!(why.contains("is not the known file"), "{why}");
        // The hash itself: SHA-256 of "abc".
        std::fs::write(dir.join("abc.txt"), b"abc").unwrap();
        assert_eq!(
            sha256_file(&dir.join("abc.txt")).as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert!(check_files(&dir, &[("abc.txt", "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD")]).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_unlockers_menu_is_marked_seen() {
        assert_eq!(menu_marked_seen("").as_deref(), Some("[Overlay]\r\nFirstLaunchMenuShown=1\r\n"));
        assert_eq!(menu_marked_seen("[Overlay]\nFirstLaunchMenuShown=1\n"), None);
        assert_eq!(
            menu_marked_seen("[Overlay]\nFirstLaunchMenuShown=0\nHotkey=F8\n").as_deref(),
            Some("[Overlay]\r\nFirstLaunchMenuShown=1\r\nHotkey=F8\r\n")
        );
        assert_eq!(
            menu_marked_seen("[Main]\nA=1\n[Overlay]\nHotkey=F8\n").as_deref(),
            Some("[Main]\r\nA=1\r\n[Overlay]\r\nHotkey=F8\r\nFirstLaunchMenuShown=1\r\n")
        );
        assert_eq!(menu_marked_seen("[Main]\nA=1").as_deref(), Some("[Main]\r\nA=1\r\n\r\n[Overlay]\r\nFirstLaunchMenuShown=1\r\n"));
    }
}
