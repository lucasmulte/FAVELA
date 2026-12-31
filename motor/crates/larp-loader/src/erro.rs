//! FAVELA: the reason the engine stopped, for the launcher.
//!
//! When the engine stops for a reason it knows, it writes one line to
//! `favela-erro.txt` (in the data directory, `LARP_DATA_DIR`, unless
//! `FAVELA_ERRO_FILE` names another file):
//!
//! ```text
//! FAVELA-ERRO: <code> <sentence>
//! ```
//!
//! The file of an earlier run is removed when a run starts ([`use_file`]),
//! so a file that is there belongs to the last run. The codes, and the
//! process's exit code with each:
//!
//! | code                 | exit code  | why                                                        |
//! |----------------------|------------|------------------------------------------------------------|
//! | `BUILD_DESCONHECIDA` | 81         | the game's executable is no build the engine knows         |
//! | `SEM_D3D12`          | 82         | no D3D12 device on any hardware adapter                    |
//! | `SEM_BARREIRAS`      | 83         | a D3D12 device, but none with enhanced barriers            |
//! | `JOGO_ABERTO`        | 88         | another game is open with the same saves (`playing`)       |
//! | `WATCHDOG`           | the fault's (0xC0000005) | the game's watchdog ended it: it saw no progress |
//!
//! `JOGO_ABERTO` is only printed: the file belongs to the game that is open.
//!
//! Exit codes 81 to 83 and 88 are ours alone (the title's restart is 75, a Rust
//! error 1); the watchdog's kill ends the process with the access violation
//! it raises, so for it only the file tells it apart.

use std::path::PathBuf;
use std::sync::OnceLock;

/// A reason the engine stops that the launcher is told of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    /// The game's executable is no build the engine knows (its BLAKE3).
    BuildDesconhecida,
    /// No D3D12 device could be made on a hardware adapter.
    SemD3d12,
    /// A D3D12 device, but no adapter with enhanced barriers.
    SemBarreiras,
    /// Another game is open with the same saves (the native engine's `playing` file, `apps/larp`
    /// `playing.rs`); the native engine ends with the same exit code.
    JogoAberto,
    /// The game's own watchdog ended the process (`hooks::HEARTBEAT`).
    Watchdog,
}

impl Code {
    /// The code as the line names it.
    pub const fn name(self) -> &'static str {
        match self {
            Code::BuildDesconhecida => "BUILD_DESCONHECIDA",
            Code::SemD3d12 => "SEM_D3D12",
            Code::SemBarreiras => "SEM_BARREIRAS",
            Code::JogoAberto => "JOGO_ABERTO",
            Code::Watchdog => "WATCHDOG",
        }
    }

    /// The process's exit code when the engine stops for this reason itself;
    /// none for the watchdog, whose fault ends the process.
    pub const fn exit_code(self) -> Option<i32> {
        match self {
            Code::BuildDesconhecida => Some(81),
            Code::SemD3d12 => Some(82),
            Code::SemBarreiras => Some(83),
            Code::JogoAberto => Some(88),
            Code::Watchdog => None,
        }
    }
}

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Where the line goes this run: `FAVELA_ERRO_FILE`, else `default`. A file
/// left there by an earlier run is removed. Only the first call counts.
pub fn use_file(default: PathBuf) {
    let file = std::env::var_os("FAVELA_ERRO_FILE").filter(|v| !v.is_empty()).map_or(default, PathBuf::from);
    if FILE.get().is_none() {
        let _ = std::fs::remove_file(&file);
        let _ = FILE.set(file);
    }
}

/// The line for `code`, on one line whatever `sentence` holds.
pub fn line(code: Code, sentence: &str) -> String {
    let flat: Vec<&str> = sentence.split_whitespace().collect();
    format!("FAVELA-ERRO: {} {}", code.name(), flat.join(" "))
}

/// Writes the line for `code` to the file ([`use_file`]) and prints it;
/// the first reason of a run is the one kept.
pub fn write(code: Code, sentence: &str) {
    static WRITTEN: OnceLock<()> = OnceLock::new();
    let text = line(code, sentence);
    eprintln!("{text}");
    if WRITTEN.set(()).is_err() {
        return;
    }
    if let Some(file) = FILE.get() {
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(file, format!("{text}\r\n"));
    }
}

/// Writes the line for `code` ([`write`]), appends it to the crash log, and
/// ends the process with the code's exit code (1 for one without).
pub fn stop(code: Code, sentence: &str) -> ! {
    write(code, sentence);
    crate::crash::append_line(&line(code, sentence));
    std::process::exit(code.exit_code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_one_line_with_the_code_first() {
        assert_eq!(
            line(Code::BuildDesconhecida, "o executável do jogo\r\nnão é a 1.0.2.1  (hash abc)"),
            "FAVELA-ERRO: BUILD_DESCONHECIDA o executável do jogo não é a 1.0.2.1 (hash abc)"
        );
        assert_eq!(line(Code::Watchdog, "x"), "FAVELA-ERRO: WATCHDOG x");
    }

    #[test]
    fn exit_codes_are_ours_alone() {
        let codes = [Code::BuildDesconhecida, Code::SemD3d12, Code::SemBarreiras, Code::JogoAberto, Code::Watchdog];
        let exits: Vec<_> = codes.iter().filter_map(|c| c.exit_code()).collect();
        assert_eq!(exits, [81, 82, 83, 88]);
        // Not 0, a Rust error's 1, nor the title's restart (75).
        assert!(exits.iter().all(|&e| e != 0 && e != 1 && e != 75));
        let names: Vec<_> = codes.iter().map(|c| c.name()).collect();
        assert_eq!(names, ["BUILD_DESCONHECIDA", "SEM_D3D12", "SEM_BARREIRAS", "JOGO_ABERTO", "WATCHDOG"]);
    }
}
