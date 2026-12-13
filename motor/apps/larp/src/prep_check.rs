//! FAVELA: `prep-check`, whether the shaders are prepared so that the next opening finds them
//! all made (the launcher's "Pronto", `larp_gpu::prep::check`).
//!
//! The same paths as `run` (the manifest beside the title's executable, as the launcher gives it
//! `prep-check <exe>`, else in `LARP_GAME_DIR`, for the title's id; `LARP_DATA_DIR`'s
//! settings file, `LARP_CACHE_DIR` or the settings' pipelines' folder) and the same settings
//! (`host_rt`, the console), so that it looks at the cache the game would use. One line of
//! JSON on stdout, the last one: `{"v":1,"ready":...,"reason":...,"listed_last":...,
//! "eta_s":...,"translator":...,"driver":...,"journal":...}`; exit 0. When it cannot tell,
//! `{"v":1,"error":...}` and exit 3. No title code runs and no window opens.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::Console;

pub fn run(exe: Option<PathBuf>, console: Option<Console>) -> Result<()> {
    match check(exe, console) {
        Ok(line) => {
            println!("{line}");
            Ok(())
        }
        Err(e) => {
            tracing::warn!(target: "larp_gpu::host", "prep-check: {e:#}");
            println!("{{\"v\":1,\"error\":{}}}", larp_hle::prep_only::json_string(&format!("{e:#}")));
            use std::io::Write;
            let _ = std::io::stdout().flush();
            std::process::exit(larp_hle::prep_only::ERROR);
        }
    }
}

fn check(exe: Option<PathBuf>, console: Option<Console>) -> Result<String> {
    let cfg = larp_core::Config::load()?;
    let game = game_dir(exe.as_deref(), cfg.game_dir.as_deref()).context("no title: give its executable (prep-check <exe>) or LARP_GAME_DIR")?;
    let config = game.join("MicrosoftGame.config");
    let manifest = std::fs::read_to_string(&config).with_context(|| format!("reading {}", config.display()))?;
    let title = larp_hle::runtime::Title::from_manifest(&manifest);
    anyhow::ensure!(title.id != 0, "{} has no title id", config.display());
    let settings = cfg.data_dir.join(format!("{:08X}", title.id)).join("settings.ini");
    let pipelines = crate::run::pipelines_dir(&cfg, &settings)?;
    let console = console.map(|console| match console {
        Console::SeriesX => larp_hle::console::Console::SeriesX,
        Console::SeriesS => larp_hle::console::Console::SeriesS,
    });
    let console = larp_hle::settings::console(console, &settings);
    let host_rt = larp_hle::settings::host_rt(&settings);
    let report = larp_hle::prep::check(&pipelines, larp_hle::prep::rt_word(host_rt), larp_hle::prep::console_word(console))
        .map_err(anyhow::Error::msg)?;
    tracing::info!(
        target: "larp_gpu::host",
        "prep-check: ready={} reason={} listed_last={} eta_s={}",
        report.ready,
        report.reason.as_str(),
        report.listed_last,
        report.eta_s
    );
    Ok(report.json())
}

/// The title's folder, as `run` has it: the executable's (the launcher passes the one it runs),
/// else `LARP_GAME_DIR`.
fn game_dir(exe: Option<&Path>, env: Option<&Path>) -> Option<PathBuf> {
    match exe {
        Some(exe) => Some(exe.parent().unwrap_or(Path::new(".")).to_owned()),
        None => env.map(Path::to_owned),
    }
}

#[cfg(test)]
#[test]
fn the_check_finds_the_title_as_run_does() {
    let exe = Path::new("D:/jogo/Content/Game.exe");
    assert_eq!(game_dir(Some(exe), Some(Path::new("E:/other"))), Some(PathBuf::from("D:/jogo/Content")));
    assert_eq!(game_dir(None, Some(Path::new("E:/other"))), Some(PathBuf::from("E:/other")));
    assert_eq!(game_dir(None, None), None);
}
