//! A trava do save: um jogo por vez com os mesmos saves.
//!
//! O Motor FAVELA novo (o nativo) e este seguram o mesmo arquivo, `<dados>\<título>\playing`, aberto sem
//! compartilhar e apagado ao fechar. Quem abre em segundo lugar espera o outro terminar e, se ele não
//! terminar, não abre: dois jogos escreveriam cada um por cima do que o outro gravou. O Windows fecha o
//! arquivo quando o processo acaba, de qualquer jeito que acabe, então não existe trava velha.
//!
//! Copiado do Tequila-FPS (GPL-3.0-or-later), `apps/larp/src/native/saves.rs`, que segue o
//! `native/crates/tequila-pc/src/system/alone.rs`. O protocolo tem de continuar igual ao dele.

use std::fs::File;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// O jogo anterior pode estar acabando de fechar.
const ENDS: Duration = Duration::from_secs(16);
/// De quanto em quanto tempo se tenta de novo.
const EVERY: Duration = Duration::from_millis(100);
/// O arquivo, na pasta do título.
const NAME: &str = "playing";

const ACCESS_DENIED: i32 = 5;
const SHARING_VIOLATION: i32 = 32;
const DELETE_ON_CLOSE: u32 = 0x0400_0000;

/// O que a trava respondeu.
#[derive(Debug)]
enum Held {
    /// É nossa enquanto o arquivo ficar aberto.
    Ours(File),
    /// Outro jogo está aberto com estes saves.
    Busy,
    /// O disco não deixa saber, o que não é motivo para não jogar.
    Unknown,
}

/// Espera até ninguém mais jogar com os saves de `folder` e segura a trava enquanto este processo viver.
/// `false`: outro jogo está aberto com eles.
pub(crate) fn alone(folder: &Path) -> bool {
    static HELD: OnceLock<File> = OnceLock::new();
    match held(folder, ENDS) {
        Held::Ours(file) => {
            let _ = HELD.set(file);
            tracing::info!(folder = %folder.display(), "saves: held by this process until it ends (playing)");
            true
        }
        Held::Busy => false,
        Held::Unknown => true,
    }
}

/// Se esta abertura segura a trava: só a que joga com os saves da pessoa. O preparo, o benchmark e as
/// prévias trabalham numa cópia dos dados.
pub(crate) fn holds() -> bool {
    holds_in(
        larp_hle::prep_only::on(),
        larp_hle::bench::product::on(),
        std::env::var("LARP_PREVIEW_CAPTURE").is_ok_and(|asked| !asked.trim().is_empty()),
    )
}

fn holds_in(preparation: bool, benchmark: bool, previews: bool) -> bool {
    !(preparation || benchmark || previews)
}

/// Uma tentativa de pegar a trava.
fn taken(folder: &Path) -> std::io::Result<File> {
    File::options().write(true).create(true).truncate(true).share_mode(0).custom_flags(DELETE_ON_CLOSE).open(folder.join(NAME))
}

fn held(folder: &Path, ends: Duration) -> Held {
    let began = Instant::now();
    let _ = std::fs::create_dir_all(folder);
    loop {
        let why = match taken(folder) {
            Ok(file) => return Held::Ours(file),
            Err(why) => why,
        };
        let over = began.elapsed() >= ends;
        match why.raw_os_error() {
            Some(SHARING_VIOLATION) if over => return Held::Busy,
            Some(SHARING_VIOLATION) => {}
            // (Acesso negado também é a resposta de um arquivo que está sendo apagado agora.)
            Some(ACCESS_DENIED) if !over => {}
            _ => {
                tracing::warn!("saves: nobody can say whether the game runs already: {}: {why}", folder.display());
                return Held::Unknown;
            }
        }
        std::thread::sleep(EVERY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};

    /// Uma pasta temporária só deste teste, apagada no fim.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let at = std::env::temp_dir().join(format!("favela-trava-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(&at).unwrap();
            Scratch(at)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Como o motor nativo pega a trava, letra por letra (`alone.rs`, `taken`): não passa pelo código
    /// daqui, para uma mudança de um lado só aparecer.
    fn native_takes(folder: &Path) -> std::io::Result<File> {
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 67108864;
        File::options().write(true).create(true).truncate(true).share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE).open(folder.join("playing"))
    }

    const CHILD: &str = "FAVELA_TESTE_TRAVA";

    /// O outro processo dos testes abaixo: segura a trava como o motor pedido até ser morto. Sem a
    /// variável não faz nada.
    #[test]
    fn the_other_process() {
        let Ok(asked) = std::env::var(CHILD) else { return };
        let (engine, folder) = asked.split_once('|').unwrap();
        let _file = match engine {
            "nativo" => native_takes(Path::new(folder)).unwrap(),
            _ => match held(Path::new(folder), Duration::ZERO) {
                Held::Ours(file) => file,
                other => panic!("{other:?}"),
            },
        };
        println!("\nsegurando");
        std::thread::sleep(Duration::from_secs(60));
    }

    /// Outro processo de verdade, já com a trava na mão.
    struct Other(Child);

    impl Other {
        fn holding(engine: &str, folder: &Path) -> Other {
            let mut child = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "playing::tests::the_other_process", "--nocapture", "--test-threads=1"])
                .env(CHILD, format!("{engine}|{}", folder.display()))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let other = Other(child);
            assert!(lines.map_while(Result::ok).any(|l| l == "segurando"), "o outro processo não pegou a trava");
            other
        }

        /// Morto por fora, como numa queda: nada do código dele corre.
        fn killed(mut self) {
            self.0.kill().unwrap();
            self.0.wait().unwrap();
        }
    }

    impl Drop for Other {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn the_second_engine_never_opens_in_either_order() {
        let at = Scratch::new("ordens");
        let folder = at.0.join("7952987A");
        std::fs::create_dir_all(&folder).unwrap();
        // O nativo primeiro: este não abre.
        let native = Other::holding("nativo", &folder);
        let began = Instant::now();
        assert!(matches!(held(&folder, Duration::from_millis(300)), Held::Busy));
        assert!(began.elapsed() >= Duration::from_millis(300), "não esperou o prazo");
        native.killed();
        // Este primeiro: o nativo não abre, e outro deste também não.
        let ours = Other::holding("favela", &folder);
        assert_eq!(native_takes(&folder).unwrap_err().raw_os_error(), Some(SHARING_VIOLATION));
        assert!(matches!(held(&folder, Duration::ZERO), Held::Busy));
        ours.killed();
        // Outra pasta de dados é outro jogador.
        let ours = Other::holding("favela", &folder);
        assert!(matches!(held(&at.0.join("outra").join("7952987A"), Duration::ZERO), Held::Ours(_)));
        ours.killed();
    }

    #[test]
    fn a_killed_process_leaves_no_lock() {
        let at = Scratch::new("morto");
        for (dies, comes) in [("nativo", "favela"), ("favela", "nativo"), ("favela", "favela")] {
            Other::holding(dies, &at.0).killed();
            assert_eq!(std::fs::read_dir(&at.0).unwrap().count(), 0, "{dies} morto deixou o arquivo");
            match comes {
                "nativo" => drop(native_takes(&at.0).unwrap()),
                _ => assert!(matches!(held(&at.0, Duration::ZERO), Held::Ours(_)), "{dies} morto ainda segura"),
            }
        }
        // Um arquivo que sobrou no disco (falta de luz) não trava ninguém e some depois.
        std::fs::write(at.0.join(NAME), b"velho").unwrap();
        assert!(matches!(held(&at.0, Duration::ZERO), Held::Ours(_)));
        assert_eq!(std::fs::read_dir(&at.0).unwrap().count(), 0);
    }

    #[test]
    fn one_that_is_closing_is_waited_for() {
        let at = Scratch::new("fechando");
        let first = native_takes(&at.0).unwrap();
        let ends = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(first);
        });
        let began = Instant::now();
        assert!(matches!(held(&at.0, ENDS), Held::Ours(_)));
        assert!((Duration::from_millis(300)..Duration::from_secs(10)).contains(&began.elapsed()));
        ends.join().unwrap();
    }

    #[test]
    fn a_folder_without_permission_is_no_reason_not_to_play() {
        let at = Scratch::new("permissao");
        let folder = at.0.join("fechada");
        std::fs::create_dir_all(&folder).unwrap();
        let icacls = |args: &[&str]| {
            let done = Command::new("icacls").arg(&folder).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status();
            assert!(done.unwrap().success(), "icacls {args:?}");
        };
        // (Escrita negada para todos, só nesta pasta temporária; tirada antes de conferir.)
        icacls(&["/deny", "*S-1-1-0:(WD)"]);
        let refused = taken(&folder).map(drop).map_err(|e| e.raw_os_error());
        let began = Instant::now();
        let answer = held(&folder, Duration::from_millis(300));
        let waited = began.elapsed();
        icacls(&["/remove:d", "*S-1-1-0"]);
        assert_eq!(refused, Err(Some(ACCESS_DENIED)));
        assert!(matches!(answer, Held::Unknown), "{answer:?}");
        assert!(waited >= Duration::from_millis(300), "acesso negado também espera: o outro pode estar saindo");
        // Uma pasta que não pode existir: joga na hora, sem esperar.
        std::fs::write(at.0.join("arquivo"), b"").unwrap();
        let began = Instant::now();
        assert!(matches!(held(&at.0.join("arquivo"), ENDS), Held::Unknown));
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn only_a_play_with_the_players_saves_holds_it() {
        assert!(holds_in(false, false, false));
        assert!(!holds_in(true, false, false) && !holds_in(false, true, false) && !holds_in(false, false, true));
    }

    /// A trava vem antes de tudo que lê ou escreve na pasta do jogador.
    #[test]
    fn it_is_taken_before_the_settings_and_the_saves() {
        let run = include_str!("run.rs");
        let at = |what: &str| run.find(what).unwrap_or_else(|| panic!("{what}"));
        let lock = at("crate::playing::alone(&title_data)");
        assert!(at("wait_for_previous();") < lock);
        for later in ["erro::use_file(", "log_crashes_to(", "apply_experiments(&settings)", "safestart::begin(", "larp_hle::settings::load("] {
            assert!(lock < at(later), "{later}");
        }
    }
}
