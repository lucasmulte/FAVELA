//! FAVELA: which of NVIDIA's DLSS files and presets the run takes, as the
//! launcher asks them (its DLSS manager: one version per component, each
//! from NVIDIA's own releases, and a preset per component).
//!
//! The variables (all optional):
//!
//! - `LARP_DLSS_PATH`: the folder of NVIDIA's models, for every component
//!   that names no folder of its own.
//! - `LARP_DLSS_SR_PATH`, `LARP_DLSS_FG_PATH`, `LARP_DLSS_RR_PATH`: the
//!   folder of one component's model (`nvngx_dlss.dll`, `nvngx_dlssg.dll`,
//!   `nvngx_dlssd.dll`). NGX takes a list of folders at its init, one list
//!   for every feature, and its headers say nothing of which folder wins
//!   when two hold the same file; so where the components' folders differ
//!   one folder is made of the three files (hard links, else copies, under
//!   the temporary folder: [`assemble`]) and NGX is given that one.
//! - `LARP_DLSS_PRESET`: Super Resolution's preset: `recommended` (or empty,
//!   `default`, `0`) for NVIDIA's own per mode, else a letter (`J`, `K`,
//!   `L`, `M`) or its number; unset: K on RTX 20/30 (larpcity/larp #6611:
//!   15% faster than M on an RTX 3080, whose tensor cores have no FP8 math),
//!   M on RTX 40/50 and any other card, and M also on RTX 20/30 when the
//!   DLSS INT8 Accelerator is asked (`LARP_DLSS_INT8`: its modes are M's and
//!   L's). A value the player set always wins.
//! - `LARP_DLSS_RR_PRESET`: Ray Reconstruction's preset (`crate::rr`, run
//!   only with `LARP_DLSS_RR=1` or `ray_reconstruction = on`): `recommended`
//!   (or unset, empty, `default`, `0`) for NVIDIA's own per mode, else a
//!   letter (`D`, `E`, `F`) or its number.
//!
//! Frame generation has no preset in NGX.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// One of the three DLSS models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Component {
    /// Super Resolution and DLAA.
    Sr,
    /// Frame generation.
    Fg,
    /// Ray Reconstruction.
    Rr,
}

pub(crate) const COMPONENTS: [Component; 3] = [Component::Sr, Component::Fg, Component::Rr];

impl Component {
    pub(crate) fn file(self) -> &'static str {
        match self {
            Component::Sr => "nvngx_dlss.dll",
            Component::Fg => "nvngx_dlssg.dll",
            Component::Rr => "nvngx_dlssd.dll",
        }
    }

    fn short(self) -> &'static str {
        match self {
            Component::Sr => "SR",
            Component::Fg => "FG",
            Component::Rr => "RR",
        }
    }

    pub(crate) fn path_variable(self) -> &'static str {
        match self {
            Component::Sr => "LARP_DLSS_SR_PATH",
            Component::Fg => "LARP_DLSS_FG_PATH",
            Component::Rr => "LARP_DLSS_RR_PATH",
        }
    }
}

/// `NVSDK_NGX_DLSS_Hint_Render_Preset_Default` (and RR's): the model's own
/// pick for each mode.
pub(crate) const RECOMMENDED: u32 = 0;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_M`, the engine's preset when none is
/// asked, from Ada on (FP8 tensor math starts there) and on any other card.
pub(crate) const PRESET_M: u32 = 13;
/// `NVSDK_NGX_DLSS_Hint_Render_Preset_K`, the first transformer model: the
/// preset when none is asked on RTX 20/30 (larpcity/larp #6611), whose tensor
/// cores have no FP8 math, so K runs faster there than M.
pub(crate) const PRESET_K: u32 = 11;

/// Super Resolution's preset when `LARP_DLSS_PRESET` is unset, for a card of
/// generation `g`: K on RTX 20/30 unless the DLSS INT8 Accelerator is asked
/// (`int8`; its modes are M's and L's), else M. Ported from larpcity/larp
/// #6611, kept to RTX 20/30: RTX 40/50 keep M, FAVELA's quality default.
pub(crate) fn sr_unset_preset(g: crate::extras::Generation, int8: bool) -> u32 {
    use crate::extras::Generation;
    match g {
        Generation::Rtx20 | Generation::Rtx30 if !int8 => PRESET_K,
        _ => PRESET_M,
    }
}

/// Super Resolution's presets NVIDIA's header (`nvsdk_ngx_defs.h`, SDK
/// 310.x) does not mark "removed" or "reverts to default": E and F
/// (deprecated), J, K, L, M.
const SR_LIVE: [u32; 6] = [5, 6, 10, 11, 12, 13];
/// Ray Reconstruction's (`nvsdk_ngx_defs_dlssd.h`): D, E, F.
const RR_LIVE: [u32; 3] = [4, 5, 6];

/// A preset variable's value: what is passed to NGX, and a warning to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Preset {
    pub(crate) value: u32,
    pub(crate) warning: Option<String>,
}

/// Reads a preset variable: `None` is unset (`unset` is taken); empty,
/// `recommended`, `recomendado`, `default`, `auto` and `0` are NVIDIA's own;
/// a letter `A`..`Z` or a number is that preset, passed even where NVIDIA's
/// header says it reverts to the default (with a warning); anything else
/// takes `unset`, with a warning.
pub(crate) fn parse_preset(variable: &str, text: Option<&str>, unset: u32, live: &[u32]) -> Preset {
    let Some(text) = text else { return Preset { value: unset, warning: None } };
    let t = text.trim();
    let value = if t.is_empty()
        || ["recommended", "recomendado", "default", "auto"].iter().any(|w| t.eq_ignore_ascii_case(w))
    {
        Some(RECOMMENDED)
    } else if let Ok(n) = t.parse::<u32>() {
        Some(n)
    } else {
        match t.to_ascii_uppercase().as_bytes() {
            [c @ b'A'..=b'Z'] => Some(u32::from(c - b'A') + 1),
            _ => None,
        }
    };
    match value {
        Some(v) if v == RECOMMENDED || live.contains(&v) => Preset { value: v, warning: None },
        Some(v) => Preset {
            value: v,
            warning: Some(format!(
                "{variable}={t}: NVIDIA's header names preset {} removed or reverting to the default; passed as asked",
                preset_name(v)
            )),
        },
        None => Preset {
            value: unset,
            warning: Some(format!("{variable}={t} is no preset (a letter, a number or 'recommended'); {} taken", preset_name(unset))),
        },
    }
}

/// `LARP_DLSS_PRESET=card` (`placa`): by the card and the mode, as
/// skuza-oss/vodka 0.9.0's Auto (`dlss.rs` `sr_preset`; GPL-3.0-or-later).
/// NVIDIA's own per mode ([`nvidia_default_for`]: M for Performance, L for
/// Ultra Performance, K for the rest), but K in every mode on RTX 20/30,
/// which have no FP8 math for M and L; unless the DLSS INT8 Accelerator is
/// asked (`int8`), whose modes are M's and L's. `None`: another value.
pub(crate) fn sr_card_preset(text: Option<&str>, g: crate::extras::Generation, int8: bool) -> Option<Preset> {
    use crate::extras::Generation;
    let t = text?.trim();
    if !["card", "placa"].iter().any(|w| t.eq_ignore_ascii_case(w)) {
        return None;
    }
    let value = match g {
        Generation::Rtx20 | Generation::Rtx30 if !int8 => PRESET_K,
        _ => RECOMMENDED,
    };
    Some(Preset { value, warning: None })
}

/// `LARP_DLSS_PRESET`'s preset; `unset` when it is unset or no preset
/// ([`sr_unset_preset`]).
pub(crate) fn sr_preset_from(text: Option<&str>, unset: u32) -> Preset {
    parse_preset("LARP_DLSS_PRESET", text, unset, &SR_LIVE)
}

pub(crate) fn rr_preset_from(text: Option<&str>) -> Preset {
    parse_preset("LARP_DLSS_RR_PRESET", text, RECOMMENDED, &RR_LIVE)
}

/// A preset's letter, or `recommended` for NVIDIA's own.
pub(crate) fn preset_name(preset: u32) -> String {
    match preset {
        RECOMMENDED => "recommended".to_owned(),
        1..=26 => char::from(b'A' + (preset - 1) as u8).to_string(),
        n => n.to_string(),
    }
}

/// The preset NVIDIA's header (SDK 310.x) names as the default of a mode
/// (`NVSDK_NGX_PerfQuality_Value`): K for DLAA, Quality, Balanced and Ultra
/// Quality, M for Performance, L for Ultra Performance. What the model
/// really takes may change with its version or a driver update.
pub(crate) fn nvidia_default_for(perf_quality: i32) -> u32 {
    match perf_quality {
        0 => 13,
        3 => 12,
        _ => 11,
    }
}

/// FAVELA (23/12): one setting of a feature that NVIDIA App or a driver
/// profile decides, as NGX's log reports it when the feature is made
/// ([`override_report`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Override<'a> {
    /// The feature by NGX's name (`SuperSampling`, `FrameGeneration`).
    pub(crate) feature: &'a str,
    /// What of it (`ModelPreset`, `ScalingFactor`).
    pub(crate) setting: &'a str,
    pub(crate) value: &'a str,
    /// Whether it ran in place of what the program asked.
    pub(crate) applied: bool,
}

impl Override<'_> {
    /// The preset that ran in place of the one asked.
    pub(crate) fn preset(&self) -> Option<u32> {
        (self.applied && self.setting == "ModelPreset").then(|| self.value.parse().ok()).flatten()
    }
}

/// NGX's line about such a setting, read; None for any other line.
pub(crate) fn override_report(line: &str) -> Option<Override<'_>> {
    let (feature, rest) = line.split_once("Feature [")?.1.split_once("] Override Reported: ")?;
    let (setting, rest) = rest.split_once(", ")?;
    let word = |name: &str| rest.split(", ").find_map(|part| part.strip_prefix(name)?.strip_prefix(": ")).map(str::trim);
    Some(Override { feature, setting, value: word("Value")?, applied: word("Applied")? == "Yes" })
}

/// Each component's folder: its own variable, else `LARP_DLSS_PATH`; empty
/// values are unset.
pub(crate) fn folders_from(get: impl Fn(&str) -> Option<String>) -> [Option<PathBuf>; 3] {
    let set = |name: &str| get(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    let base = set("LARP_DLSS_PATH");
    COMPONENTS.map(|c| set(c.path_variable()).or_else(|| base.clone()).map(PathBuf::from))
}

/// A folder's name as compared: separators and case as Windows takes them.
fn same_folder(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// The one folder for NGX: the components' folder where they share one (or
/// only one is named), else `None` with the files of each to put together.
pub(crate) fn one_folder(folders: &[Option<PathBuf>; 3]) -> Result<Option<PathBuf>, Vec<(&'static str, PathBuf)>> {
    let named: Vec<&PathBuf> = folders.iter().flatten().collect();
    match named.first() {
        None => Ok(None),
        Some(first) if named.iter().all(|f| same_folder(f, first)) => Ok(Some((*first).clone())),
        Some(_) => Err(COMPONENTS
            .iter()
            .zip(folders)
            .filter_map(|(c, f)| f.as_ref().map(|f| (c.file(), f.join(c.file()))))
            .filter(|(_, file)| file.is_file())
            .collect()),
    }
}

/// Puts `files` (a name and the file it is) together in a folder under
/// `parent`, named for the files' paths, sizes and times, so a run with the
/// same files finds it made: each by a hard link, else a copy; a file there
/// of the same size is kept. Other folders under `parent` are removed where
/// they can be (one whose model a running program holds stays).
pub(crate) fn assemble(parent: &Path, files: &[(&str, PathBuf)]) -> std::io::Result<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    for (name, source) in files {
        let meta = std::fs::metadata(source)?;
        name.hash(&mut hasher);
        source.to_string_lossy().to_lowercase().hash(&mut hasher);
        meta.len().hash(&mut hasher);
        meta.modified().ok().hash(&mut hasher);
    }
    let folder = parent.join(format!("mix-{:016x}", hasher.finish()));
    std::fs::create_dir_all(&folder)?;
    for (name, source) in files {
        let target = folder.join(name);
        let len = std::fs::metadata(source)?.len();
        if std::fs::metadata(&target).is_ok_and(|m| m.len() == len) {
            continue;
        }
        let _ = std::fs::remove_file(&target);
        if std::fs::hard_link(source, &target).is_err() {
            std::fs::copy(source, &target)?;
        }
    }
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path != folder && entry.file_name().to_string_lossy().starts_with("mix-") {
                let _ = std::fs::remove_dir_all(&path);
            }
        }
    }
    Ok(folder)
}

/// A file's version (`VS_FIXEDFILEINFO`'s file version), as `a.b.c.d`.
pub(crate) fn file_version(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    let w: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect();
    let mut handle = 0;
    // SAFETY: a terminated path.
    let size = unsafe { GetFileVersionInfoSizeW(w.as_ptr(), &mut handle) };
    if size == 0 {
        return None;
    }
    let mut data = vec![0u8; size as usize];
    // SAFETY: a buffer of `size` bytes.
    if unsafe { GetFileVersionInfoW(w.as_ptr(), 0, size, data.as_mut_ptr().cast()) } == 0 {
        return None;
    }
    let root: Vec<u16> = "\\".encode_utf16().chain(Some(0)).collect();
    let mut info: *mut std::ffi::c_void = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: the block just read; the root asks for the fixed information.
    if unsafe { VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut info, &mut len) } == 0
        || info.is_null()
        || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
    {
        return None;
    }
    // SAFETY: VerQueryValueW points into `data` at a whole VS_FIXEDFILEINFO.
    let fixed = unsafe { std::ptr::read_unaligned(info.cast::<VS_FIXEDFILEINFO>()) };
    if fixed.dwSignature != 0xFEEF_04BD {
        return None;
    }
    Some(format!(
        "{}.{}.{}.{}",
        fixed.dwFileVersionMS >> 16,
        fixed.dwFileVersionMS & 0xFFFF,
        fixed.dwFileVersionLS >> 16,
        fixed.dwFileVersionLS & 0xFFFF
    ))
}

/// What the run takes: the folder NGX is given, and the presets.
pub(crate) struct Picked {
    /// The folder given to NGX's init.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) sr_preset: u32,
    /// Ray Reconstruction's preset (`crate::rr`).
    pub(crate) rr_preset: u32,
    /// The line [`picked`] says once.
    pub(crate) line: String,
}

/// Reads the variables once, puts a folder together where the components'
/// folders differ, and says at INFO the models' versions and the presets.
pub(crate) fn picked() -> &'static Picked {
    static PICKED: OnceLock<Picked> = OnceLock::new();
    PICKED.get_or_init(|| {
        let get = |name: &str| std::env::var(name).ok();
        let sr_text = get("LARP_DLSS_PRESET");
        let (generation, int8) = (crate::extras::card_generation(), crate::extras::int8_asked());
        let unset = sr_unset_preset(generation, int8);
        let sr = sr_card_preset(sr_text.as_deref(), generation, int8)
            .unwrap_or_else(|| sr_preset_from(sr_text.as_deref(), unset));
        let sr_source = match (&sr_text, unset) {
            (Some(_), _) if sr.warning.is_none() || sr.value != unset => "LARP_DLSS_PRESET",
            (_, PRESET_K) => "default for RTX 20/30 (larpcity/larp #6611)",
            _ if int8 && matches!(generation, crate::extras::Generation::Rtx20 | crate::extras::Generation::Rtx30) => {
                "default (M kept: LARP_DLSS_INT8 asked)"
            }
            _ => "default",
        };
        let rr = rr_preset_from(get("LARP_DLSS_RR_PRESET").as_deref());
        for warning in [&sr.warning, &rr.warning].into_iter().flatten() {
            tracing::warn!("DLSS: {warning}");
        }
        let folders = folders_from(get);
        let folder = match one_folder(&folders) {
            Ok(folder) => folder,
            Err(files) => {
                let parent = std::env::temp_dir().join("favela-ngx");
                match assemble(&parent, &files) {
                    Ok(made) => Some(made),
                    Err(e) => {
                        let fallback = folders[0].clone();
                        tracing::warn!(
                            error = %e,
                            "DLSS: the components' folders differ and could not be put together in {}; NGX is given \
                             Super Resolution's folder only",
                            parent.display()
                        );
                        fallback
                    }
                }
            }
        };
        let models: Vec<String> = COMPONENTS
            .iter()
            .zip(&folders)
            .map(|(c, from)| {
                let file = folder.as_ref().map(|f| f.join(c.file()));
                let version = file.as_deref().filter(|f| f.is_file()).and_then(file_version);
                let unused = if *c == Component::Rr { ", used with Ray Reconstruction on: LARP_DLSS_RR" } else { "" };
                match (version, from) {
                    (Some(v), Some(from)) => format!("{} {} {v} (from {}{unused})", c.short(), c.file(), from.display()),
                    (None, Some(from)) if from.join(c.file()).is_file() => {
                        format!("{} {} of no version read (from {}{unused})", c.short(), c.file(), from.display())
                    }
                    (_, Some(from)) => format!("{} {} not in {}{unused}", c.short(), c.file(), from.display()),
                    (_, None) => format!("{} {} from no folder (NGX looks beside the program){unused}", c.short(), c.file()),
                }
            })
            .collect();
        let sr_preset = match sr.value {
            RECOMMENDED => "recommended by NVIDIA (the header's defaults: K for DLAA/Quality/Balanced, M for \
                            Performance, L for Ultra Performance)"
                .to_owned(),
            v => preset_name(v),
        };
        let line = format!(
            "DLSS models: {}; SR preset {sr_preset} ({sr_source}); RR preset {} (LARP_DLSS_RR_PRESET); \
             NGX folder {}",
            models.join("; "),
            preset_name(rr.value),
            folder.as_ref().map_or("none".to_owned(), |f| f.display().to_string()),
        );
        tracing::info!("{line}");
        Picked { folder, sr_preset: sr.value, rr_preset: rr.value, line }
    })
}

/// Says once, after NGX made a feature, which file of `file` the process
/// has loaded and its version: NGX may take a model other than the folder's
/// (a newer one the driver keeps).
pub(crate) fn say_loaded(file: &'static str, said: &AtomicBool) {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    if said.swap(true, Relaxed) {
        return;
    }
    let w: Vec<u16> = file.encode_utf16().chain(Some(0)).collect();
    // SAFETY: a terminated name; the handle is not kept.
    let module = unsafe { GetModuleHandleW(w.as_ptr()) };
    if module.is_null() {
        tracing::info!("DLSS: no module named {file} is loaded after the feature was made (NGX took a model of another name)");
        // FAVELA (13/12, M0 of the DLSS SR study): which ones it took, by
        // the modules loaded whose names start as NVIDIA's models' do.
        for path in loaded_like("nvngx_dlss") {
            tracing::info!(
                version = file_version(&path).as_deref().unwrap_or("unread"),
                "DLSS: after {file} was asked for, a model loaded is {}",
                crate::nr_final::for_the_log(&path.display().to_string())
            );
        }
        return;
    }
    let mut buffer = vec![0u16; 1024];
    // SAFETY: a loaded module and a buffer of its length.
    let len = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    let path = PathBuf::from(String::from_utf16_lossy(&buffer[..len.min(buffer.len())]));
    tracing::info!(
        version = file_version(&path).as_deref().unwrap_or("unread"),
        "DLSS: the model loaded is {}",
        crate::nr_final::for_the_log(&path.display().to_string())
    );
}

/// The paths of the modules this process has loaded whose file names start
/// with `prefix` (no matter the case).
fn loaded_like(prefix: &str) -> Vec<PathBuf> {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut modules: Vec<HMODULE> = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0u32;
    // SAFETY: our own process's pseudo handle, a buffer of its byte length.
    let listed = unsafe {
        K32EnumProcessModules(
            GetCurrentProcess(),
            modules.as_mut_ptr(),
            (modules.len() * std::mem::size_of::<HMODULE>()) as u32,
            &mut needed,
        )
    };
    if listed == 0 {
        return Vec::new();
    }
    modules.truncate((needed as usize / std::mem::size_of::<HMODULE>()).min(modules.len()));
    let prefix = prefix.to_ascii_lowercase();
    let mut buffer = vec![0u16; 1024];
    modules
        .into_iter()
        .filter_map(|module| {
            // SAFETY: a module of ours (one unloaded since gives 0) and a
            // buffer of its length.
            let len = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
            let path = PathBuf::from(String::from_utf16_lossy(&buffer[..len.min(buffer.len())]));
            let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
            name.starts_with(&prefix).then_some(path)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sr_preset_card_is_nvidias_per_mode_but_k_on_rtx_20_30() {
        use crate::extras::Generation;
        let value = |text, g, int8| sr_card_preset(Some(text), g, int8).map(|p| p.value);
        for old in [Generation::Rtx20, Generation::Rtx30] {
            assert_eq!(value("card", old, false), Some(PRESET_K));
            assert_eq!(value("card", old, true), Some(RECOMMENDED));
        }
        for newer in [Generation::Rtx40, Generation::Rtx50OrNewer, Generation::Other] {
            assert_eq!(value(" Placa ", newer, false), Some(RECOMMENDED));
        }
        // VODKA's table by mode: Performance M, Ultra Performance L, the rest K.
        assert_eq!([0, 1, 2, 3].map(nvidia_default_for), [PRESET_M, PRESET_K, PRESET_K, 12]);
        // What was asked before says the same as before.
        for text in ["K", "recommended", "auto", "", "13"] {
            assert_eq!(sr_card_preset(Some(text), Generation::Rtx30, false), None, "{text:?}");
        }
        assert_eq!(sr_card_preset(None, Generation::Rtx30, false), None);
    }

    #[test]
    fn sr_preset_unset_stays_m_and_recommended_is_nvidias() {
        assert_eq!(sr_preset_from(None, PRESET_M), Preset { value: PRESET_M, warning: None });
        for text in ["", "  ", "recommended", "Recomendado", "DEFAULT", "auto", "0"] {
            assert_eq!(sr_preset_from(Some(text), PRESET_M), Preset { value: RECOMMENDED, warning: None }, "{text:?}");
        }
    }

    #[test]
    fn sr_unset_preset_is_k_on_rtx_20_30_only() {
        use crate::extras::Generation;
        // larpcity/larp #6611, kept to RTX 20/30: K is 11, M is 13.
        assert_eq!(sr_unset_preset(Generation::Rtx20, false), 11);
        assert_eq!(sr_unset_preset(Generation::Rtx30, false), 11);
        assert_eq!(sr_unset_preset(Generation::Rtx40, false), 13);
        assert_eq!(sr_unset_preset(Generation::Rtx50OrNewer, false), 13);
        assert_eq!(sr_unset_preset(Generation::Other, false), 13);
        // The INT8 Accelerator's modes are M's and L's: M stays.
        assert_eq!(sr_unset_preset(Generation::Rtx30, true), 13);
        assert_eq!(sr_unset_preset(Generation::Rtx20, true), 13);
    }

    #[test]
    fn a_preset_the_player_sets_wins_over_the_card_default() {
        let k = PRESET_K;
        assert_eq!(sr_preset_from(None, k).value, 11);
        assert_eq!(sr_preset_from(Some("M"), k).value, 13);
        assert_eq!(sr_preset_from(Some("recommended"), k).value, RECOMMENDED);
        assert_eq!(sr_preset_from(Some("K"), PRESET_M).value, 11);
        // Not a preset: the card's default, with a warning.
        let bad = sr_preset_from(Some("ultra"), k);
        assert_eq!(bad.value, 11);
        assert!(bad.warning.is_some());
    }

    #[test]
    fn sr_preset_letters_and_numbers() {
        assert_eq!(sr_preset_from(Some("k"), PRESET_M).value, 11);
        assert_eq!(sr_preset_from(Some(" M "), PRESET_M).value, 13);
        assert_eq!(sr_preset_from(Some("J"), PRESET_M).value, 10);
        assert_eq!(sr_preset_from(Some("L"), PRESET_M).value, 12);
        assert_eq!(sr_preset_from(Some("11"), PRESET_M).value, 11);
        assert!(sr_preset_from(Some("K"), PRESET_M).warning.is_none());
        // Reverting ones are passed, with a warning.
        let n = sr_preset_from(Some("N"), PRESET_M);
        assert_eq!(n.value, 14);
        assert!(n.warning.is_some());
        // Not a preset: M, with a warning.
        let bad = sr_preset_from(Some("ultra"), PRESET_M);
        assert_eq!(bad.value, PRESET_M);
        assert!(bad.warning.is_some());
    }

    #[test]
    fn rr_preset_defaults_to_recommended() {
        assert_eq!(rr_preset_from(None), Preset { value: RECOMMENDED, warning: None });
        assert_eq!(rr_preset_from(Some("D")), Preset { value: 4, warning: None });
        assert_eq!(rr_preset_from(Some("e")).value, 5);
        assert!(rr_preset_from(Some("K")).warning.is_some());
        assert_eq!(rr_preset_from(Some("??")).value, RECOMMENDED);
    }

    #[test]
    fn preset_names() {
        assert_eq!(preset_name(0), "recommended");
        assert_eq!(preset_name(11), "K");
        assert_eq!(preset_name(13), "M");
        assert_eq!(preset_name(40), "40");
        assert_eq!(nvidia_default_for(5), 11);
        assert_eq!(nvidia_default_for(0), 13);
        assert_eq!(nvidia_default_for(3), 12);
    }

    /// The lines of NGX 310.9.16 on a PC whose NVIDIA App picks the presets.
    #[test]
    fn what_the_driver_runs_in_place_of_the_preset_asked_is_read() {
        let said = |rest: &str| format!("[2026-12-20 13:35:51] [NGXOverrideStatusCallback:2325] {rest}");
        let sr = said("Feature [SuperSampling] Override Reported: ModelPreset, Value: 13, Requested: Yes, Applied: Yes, Is Latest: No");
        let read = override_report(&sr).expect("an override");
        assert_eq!(read, Override { feature: "SuperSampling", setting: "ModelPreset", value: "13", applied: true });
        assert_eq!(read.preset().map(preset_name).as_deref(), Some("M"));
        let fg = said("Feature [FrameGeneration] Override Reported: ModelPreset, Value: 1, Requested: Yes, Applied: Yes, Is Latest: No");
        let read = override_report(&fg).expect("an override");
        assert_eq!((read.feature, read.preset()), ("FrameGeneration", Some(1)));
        // Asked by the App and not taken up; and another setting than the preset.
        let scale = said("Feature [SuperSampling] Override Reported: ScalingFactor, Value: 0.000000, Requested: Yes, Applied: No, Is Latest: No");
        let read = override_report(&scale).expect("an override");
        assert_eq!((read.setting, read.applied, read.preset()), ("ScalingFactor", false, None));
        let kept = sr.replace("Applied: Yes", "Applied: No");
        assert_eq!(override_report(&kept).and_then(|read| read.preset()), None);
        let scaled = scale.replace("Applied: No", "Applied: Yes");
        assert_eq!(override_report(&scaled).and_then(|read| read.preset()), None);
        // The line ends the callback leaves, and a value that is no number.
        let ended = sr.replace(", Requested: Yes, Applied: Yes, Is Latest: No", ", Applied: Yes\r\n");
        assert_eq!(override_report(&ended).and_then(|read| read.preset()), Some(13));
        assert_eq!(override_report(&sr.replace("13", "M")).and_then(|read| read.preset()), None);
        for other in [
            "",
            "[2026-12-20 13:34:54] [NGXSecureLoadFeature:1408] Feature dlss override enabled",
            "[2026-12-20 13:35:51] [NVSDK_NGX_CreateFeature_Validate:762] app id is 141959980",
            "Feature [SuperSampling] Override Reported: ModelPreset",
            "Feature [SuperSampling] Override Reported: ModelPreset, Value: 13",
        ] {
            assert_eq!(override_report(other), None, "{other:?}");
        }
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: std::collections::HashMap<String, String> =
            pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn folders_fall_back_to_the_model_folder() {
        assert_eq!(folders_from(env(&[])), [None, None, None]);
        let f = folders_from(env(&[("LARP_DLSS_PATH", r"C:\base"), ("LARP_DLSS_FG_PATH", r"C:\fg"), ("LARP_DLSS_SR_PATH", "  ")]));
        assert_eq!(f, [Some(PathBuf::from(r"C:\base")), Some(PathBuf::from(r"C:\fg")), Some(PathBuf::from(r"C:\base"))]);
        let only = folders_from(env(&[("LARP_DLSS_SR_PATH", r"C:\sr")]));
        assert_eq!(only, [Some(PathBuf::from(r"C:\sr")), None, None]);
    }

    #[test]
    fn one_folder_when_they_share_it() {
        assert_eq!(one_folder(&[None, None, None]), Ok(None));
        let same = [Some(PathBuf::from(r"C:\A\")), Some(PathBuf::from("c:/a")), None];
        assert_eq!(one_folder(&same), Ok(Some(PathBuf::from(r"C:\A\"))));
    }

    #[test]
    fn differing_folders_are_put_together() {
        let root = std::env::temp_dir().join(format!("favela-ngxfiles-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b) = (root.join("v1"), root.join("v2"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        for (dir, tag) in [(&a, "one"), (&b, "two")] {
            for c in COMPONENTS {
                std::fs::write(dir.join(c.file()), format!("{tag} {}", c.file())).unwrap();
            }
        }
        // SR from v2, the rest from v1.
        let folders = [Some(b.clone()), Some(a.clone()), Some(a.clone())];
        let files = one_folder(&folders).expect_err("two folders");
        assert_eq!(files.len(), 3);
        let parent = root.join("mixes");
        let made = assemble(&parent, &files).unwrap();
        assert_eq!(std::fs::read_to_string(made.join("nvngx_dlss.dll")).unwrap(), "two nvngx_dlss.dll");
        assert_eq!(std::fs::read_to_string(made.join("nvngx_dlssg.dll")).unwrap(), "one nvngx_dlssg.dll");
        assert_eq!(std::fs::read_to_string(made.join("nvngx_dlssd.dll")).unwrap(), "one nvngx_dlssd.dll");
        // The same files: the same folder.
        assert_eq!(assemble(&parent, &files).unwrap(), made);
        // Another pick: another folder, and the old one goes.
        let other = one_folder(&[Some(a.clone()), Some(b.clone()), None]).expect_err("two folders");
        assert_eq!(other.len(), 2);
        let made2 = assemble(&parent, &other).unwrap();
        assert_ne!(made2, made);
        assert!(!made.exists());
        assert_eq!(std::fs::read_to_string(made2.join("nvngx_dlssg.dll")).unwrap(), "two nvngx_dlssg.dll");
        assert!(!made2.join("nvngx_dlssd.dll").exists());
        // A component's file missing from its folder is left out.
        std::fs::remove_file(b.join("nvngx_dlssg.dll")).unwrap();
        let missing = one_folder(&[Some(a.clone()), Some(b.clone()), Some(a.clone())]).expect_err("two folders");
        assert_eq!(missing.iter().map(|(n, _)| *n).collect::<Vec<_>>(), ["nvngx_dlss.dll", "nvngx_dlssd.dll"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_windows_file_has_a_version() {
        let kernel = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into()))
            .join(r"System32\kernel32.dll");
        let v = file_version(&kernel).expect("kernel32's version");
        assert_eq!(v.split('.').count(), 4, "{v}");
        assert!(file_version(Path::new(r"C:\no\such\file.dll")).is_none());
    }
}
