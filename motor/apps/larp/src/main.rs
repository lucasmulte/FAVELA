//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod advisor;
mod agility;
mod alloc16;
mod scene_queue;
mod batch_contexts;
mod census;
mod copyback;
#[cfg(windows)]
mod dpi;
mod few_cores;
mod gi_ultra;
mod guards;
mod header;
mod heap_events;
mod hooks;
mod inspect;
mod list_prefetch;
mod mips;
mod mods;
#[cfg(windows)]
mod nvprofile;
mod pieces;
#[cfg(windows)]
mod playing;
mod prep_check;
mod rain;
mod record_order;
mod run;
mod shader;
mod subrender;
mod translate;
mod ultrawide;
mod ultrawide_vi;
mod ziplogs;

use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

#[derive(Parser)]
#[command(
    name = "larp",
    version,
    about = "Run an Xbox Series title natively on Windows"
)]
struct Cli {
    /// Display language (e.g. en, de, fr, pl, pt-BR, tr, zh-CN, zh-TW, auto).
    #[arg(long, global = true, value_name = "TAG")]
    lang: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`LARP_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory), in place
        /// of the one chosen in the menu (the settings file's `console`).
        #[arg(long, value_enum)]
        console: Option<Console>,
        /// The title's budget for streamed memory (texture levels and
        /// geometry) in MB, in place of the one it sets for the console it
        /// sees: for a card with less memory than that console. Lower
        /// only; the title drops levels to fit.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card. With `%`, a part
        /// of the card's own memory (`75%`).
        #[arg(long, value_name = "MB or %")]
        card_budget: Option<larp_hle::cardmem::CardBudget>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    /// Bundle the latest logs and settings into a `.zip` with the Windows
    /// username stripped out for safe bug reports.
    ZipLogs,
    /// FAVELA: whether the shaders are prepared, so that the next opening finds them all made
    /// (the launcher's "Pronto"): one line of JSON on stdout; exit 0 when it could tell, 3 when
    /// not. Runs no title code and opens no window (a device is made, to know the driver's
    /// folder of blobs).
    PrepCheck {
        /// The title's executable, as `run` is given it (its folder has the manifest, so the
        /// title's id and settings file); without it, `LARP_GAME_DIR`.
        exe: Option<PathBuf>,
        /// The console the title sees, as `run --console` gives it.
        #[arg(long, value_enum)]
        console: Option<Console>,
    },
    /// Write the stacks of the running process `pid` to `file` (the engine
    /// starts this itself when the picture freezes).
    #[cfg(windows)]
    #[command(hide = true)]
    FreezeDump { pid: u32, file: PathBuf },
    /// Inspect or set NVIDIA's shader heap (driver setting `0x001ABC0F`) to
    /// 1024 or 2048 MiB to prevent `0x887A0005` Device Lost crashes.
    #[cfg(windows)]
    NvProfile {
        /// Set the shader heap to 1024 or 2048 MiB (requires Administrator).
        #[arg(long, value_name = "MB")]
        mb: Option<u32>,
        /// Remove the "Larp (shader heap)" profile (requires Administrator).
        #[arg(long)]
        remove: bool,
        /// Extra executable names to include alongside `larp.exe`.
        #[arg(long = "exe", value_name = "EXE")]
        exes: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

fn main() -> Result<()> {
    larp_core::logging::init();
    larp_tracy::thread_name("larp-main");
    larp_tracy::wait_for_profiler();
    let cli = Cli::parse();
    // FAVELA: the launcher's preparation of the shaders, before any thread (`larp_gpu::prep_only`).
    if matches!(cli.command, Command::Run { execute: true, .. }) {
        prep_only_env();
    }
    larp_core::i18n::initialize(cli.lang.as_deref());
    match cli.command {
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
        } => {
            // `LARP_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = std::env::var("LARP_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                larp_hle::translate_as_host(n);
            }
            translate::run(paths, validate, pipelines, list, jobs)
        }
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            // The log's first lines: which build this is and what it runs on
            // (larpcity/larp 6bb0147).
            header::print(&run_options(unimplemented, strict, execute, console, stream_budget, card_budget, title_args.len()));
            // FAVELA: `LARP_DPI_AWARE=1`, before any window (larpcity/larp#2600).
            #[cfg(windows)]
            dpi::declare();
            if execute {
                advisor::check();
                mods::load_mods();
            }
            run::run(
                &exe,
                unimplemented,
                strict,
                execute,
                console,
                stream_budget,
                card_budget,
                &title_args,
            )
        }
        Command::Config => show_config(),
        Command::ZipLogs => ziplogs::run(),
        Command::PrepCheck { exe, console } => prep_check::run(exe, console),
        #[cfg(windows)]
        Command::FreezeDump { pid, file } => Ok(larp_hle::write_dump(pid, &file)?),
        #[cfg(windows)]
        Command::NvProfile { mb, remove, exes } => {
            let own = std::env::current_exe()
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
            let names = nvprofile::exe_names(own.as_deref(), &exes);
            if remove {
                nvprofile::remove()
            } else if let Some(mb) = mb {
                nvprofile::install(mb, &names)
            } else {
                nvprofile::status(&names)
            }
        }
    }
}

/// FAVELA: `LARP_PREP_ONLY=1`, the launcher's preparation of the shaders
/// (`larp_gpu::prep_only`), before any thread: refused without a data folder of its own
/// (`LARP_DATA_DIR`; code 7: the player's saves are never used); the start screen answered
/// (`LARP_AUTO_START=1`); and nothing of the player's runs ([`stripped_in_prep_only`]).
fn prep_only_env() {
    // (And the player's benchmark's, `LARP_BENCH_PRODUTO=1`: refused unless on a copy.)
    larp_hle::bench::product::begin();
    if !larp_hle::prep_only::on() {
        return;
    }
    if prep_only_refused(std::env::var_os("LARP_DATA_DIR").as_deref()) {
        tracing::error!(target: "larp_gpu::host", "prep-only: refused: no LARP_DATA_DIR");
        std::process::exit(larp_hle::prep_only::NO_DATA_DIR);
    }
    let stripped: Vec<std::ffi::OsString> =
        std::env::vars_os().map(|(k, _)| k).filter(|k| stripped_in_prep_only(&k.to_string_lossy())).collect();
    // SAFETY: no other thread runs yet.
    unsafe {
        std::env::set_var("LARP_AUTO_START", "1");
        for k in &stripped {
            std::env::remove_var(k);
        }
    }
    tracing::info!(target: "larp_gpu::host", stripped = stripped.len(), "prep-only: LARP_AUTO_START=1, the player's extras off");
}

/// Whether the preparation is refused with this `LARP_DATA_DIR`: none, or empty (the data
/// folder would be the player's own, with its saves).
fn prep_only_refused(data_dir: Option<&std::ffi::OsStr>) -> bool {
    data_dir.is_none_or(|d| d.is_empty())
}

/// The variables the launcher's preparation of the shaders goes without: the overlay of
/// rates, the previews' capture, the DualSense's extras (speaker, haptics, lights, triggers),
/// online play, the trainer and the mods' tests. None of them changes a pipeline.
fn stripped_in_prep_only(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n == "LARP_PERF_OVERLAY"
        || n.starts_with("LARP_PREVIEW_CAPTURE")
        || n == "LARP_DUALSENSE"
        || n.starts_with("LARP_DS_")
        || n.starts_with("LARP_HAPTICS")
        || n.starts_with("LARP_SPEAKER")
        || n.starts_with("FAVELA_ONLINE")
        || n == "LARP_TRAINER"
        || n.starts_with("LARP_MODS_PROVA")
        || n == "LARP_MODS_SCRIPT"
}

#[cfg(test)]
#[test]
fn the_preparation_never_uses_the_players_data_folder() {
    assert!(prep_only_refused(None));
    assert!(prep_only_refused(Some(std::ffi::OsStr::new(""))));
    assert!(!prep_only_refused(Some(std::ffi::OsStr::new("C:/cache/preparo-trabalho/dados"))));
    assert_eq!(larp_hle::prep_only::NO_DATA_DIR, 7);
}

#[cfg(test)]
#[test]
fn the_preparation_goes_without_the_players_extras() {
    for name in ["LARP_PERF_OVERLAY", "LARP_PREVIEW_CAPTURE", "LARP_PREVIEW_CAPTURE_DIR", "LARP_DS_SPEAKER", "larp_ds_haptics", "LARP_DUALSENSE", "FAVELA_ONLINE_SERVIDOR", "LARP_TRAINER", "LARP_MODS_PROVA_FOTOS"] {
        assert!(stripped_in_prep_only(name), "{name}");
    }
    // What the cache's keys and the run need stays.
    for name in ["LARP_CACHE_DIR", "LARP_DATA_DIR", "LARP_SHADER_REPLACE", "LARP_HDR", "LARP_DISPLAY_MODE", "LARP_CORES", "LARP_BCPACK_TABLES", "LARP_AUTO_START", "LARP_PREP_STATUS", "LARP_DSTORAGE"] {
        assert!(!stripped_in_prep_only(name), "{name}");
    }
}

/// `larp run`'s options in words, for the log's `launch` line: the ones
/// given, without the title's path or its arguments' text. From
/// larpcity/larp 6bb0147 (GPL-3.0-or-later).
fn run_options(
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Option<Console>,
    stream_budget: Option<u64>,
    card_budget: Option<larp_hle::cardmem::CardBudget>,
    title_args: usize,
) -> String {
    let mut options = Vec::new();
    match console {
        Some(Console::SeriesX) => options.push("--console series-x".to_owned()),
        Some(Console::SeriesS) => options.push("--console series-s".to_owned()),
        None => options.push("no --console (the settings menu's choice, else Series X)".to_owned()),
    }
    if execute {
        options.push("--execute".to_owned());
    }
    if strict {
        options.push("--strict".to_owned());
    }
    if matches!(unimplemented, Unimplemented::Zero) {
        options.push("--unimplemented zero".to_owned());
    }
    if let Some(mb) = stream_budget {
        options.push(format!("--stream-budget {mb}"));
    }
    if let Some(budget) = card_budget {
        options.push(format!("--card-budget {budget}"));
    }
    if title_args > 0 {
        options.push(format!("{title_args} arguments for the title"));
    }
    options.join(" ")
}

#[cfg(test)]
#[test]
fn run_options_are_said_without_the_titles_path() {
    assert_eq!(
        run_options(Unimplemented::Trap, false, true, Some(Console::SeriesS), None, Some(larp_hle::cardmem::CardBudget::Mb(6144)), 0),
        "--console series-s --execute --card-budget 6144"
    );
    assert_eq!(
        run_options(Unimplemented::Zero, true, false, None, Some(2500), None, 2),
        "no --console (the settings menu's choice, else Series X) --strict --unimplemented zero --stream-budget 2500 2 arguments for the title"
    );
}

/// The title's profile folder under the data directory and its saves and
/// storage folders, from its manifest; `None` without a title id. From
/// larpcity/larp dfbf34e (#4221), GPL-3.0-or-later.
fn title_profile_paths(data_dir: &Path, manifest: &str) -> Option<(u32, PathBuf, PathBuf, PathBuf)> {
    let title_id = larp_hle::runtime::Title::from_manifest(manifest).id;
    (title_id != 0).then(|| {
        let profile = data_dir.join(format!("{title_id:08X}"));
        (title_id, profile.clone(), profile.join("saves"), profile.join("storage"))
    })
}

#[cfg(test)]
#[test]
fn config_resolves_title_specific_save_and_storage_paths() {
    let data_dir = PathBuf::from("data");
    let manifest = "<Game><TitleId>7952987A</TitleId></Game>";
    let (title_id, profile, saves, storage) = title_profile_paths(&data_dir, manifest).expect("manifest has a title id");
    assert_eq!(title_id, 0x7952_987A);
    assert_eq!(profile, data_dir.join("7952987A"));
    assert_eq!(saves, profile.join("saves"));
    assert_eq!(storage, profile.join("storage"));
    assert!(title_profile_paths(Path::new("data"), "<Game/>").is_none());
}

fn show_config() -> Result<()> {
    let cfg = larp_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    let tag = larp_core::i18n::language();
    let lang_name = larp_core::i18n::language_name(tag).unwrap_or(tag);
    println!("language    : {tag} ({lang_name})");
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    let title_paths = cfg
        .game_dir
        .as_deref()
        .and_then(|dir| std::fs::read_to_string(dir.join("MicrosoftGame.config")).ok())
        .and_then(|manifest| title_profile_paths(&cfg.data_dir, &manifest));
    if let Some((title_id, profile, saves, storage)) = title_paths {
        println!("title_id    : {title_id:08X}");
        println!("profile_dir : {}", profile.display());
        println!("saves_dir   : {}", saves.display());
        println!("storage_dir : {}", storage.display());
    } else {
        println!("save_paths  : (unresolved; LARP_GAME_DIR must contain MicrosoftGame.config with Game/TitleId)");
    }
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = larp_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`LARP_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = larp_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and LARP_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}
