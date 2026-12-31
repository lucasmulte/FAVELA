//! A sessão online do FAVELA. O lançador põe a ponte (`sixm_host.dll`) na pasta de mods da partida e deixa o cliente (`sixm.dll`) onde o instalou, com
//! as somas dos dois já conferidas, e diz em `FAVELA_ONLINE` que é uma sessão e em `SIXM_CLIENT_DLL` onde o cliente está. O programa do jogo precisa do
//! par com os nomes dele: a pasta da ponte em `TEQUILA_FMP_PAIR` e o cliente em [`CLIENTE`].
use std::path::{Path, PathBuf};
use std::process::Command;

/// O cliente da sessão, por inteiro (`tequila-pc`, `mods/favela_online.rs`).
pub(super) const CLIENTE: &str = "FAVELA_FMP_CLIENTE";
/// Onde o adaptador do motor fica guardado: nunca é o cliente de verdade.
const ADAPTADOR: &str = "tequila-fmp-v7";
/// O que é só desta partida e não pode ficar de outra.
pub(super) const DA_PARTIDA: [&str; 4] = [CLIENTE, "FAVELA_FMP_ENTRADA", "SIXM_TITLE_BASE", "TEQUILA_FMP_V7_WORLD"];

/// O que o lançador disse da sessão.
#[derive(Default)]
pub(super) struct Dito {
    pub(super) modo: Option<String>,
    pub(super) cliente: Option<PathBuf>,
    /// O de uma partida que abriu esta de novo pelo menu: lá `SIXM_CLIENT_DLL` pode já ser o adaptador.
    pub(super) antes: Option<PathBuf>,
    pub(super) registro: Option<PathBuf>,
    pub(super) so_a_camada: bool,
}

impl Dito {
    pub(super) fn agora() -> Self {
        let caminho = |nome: &str| std::env::var_os(nome).filter(|v| !v.is_empty()).map(PathBuf::from);
        Self {
            modo: std::env::var("FAVELA_ONLINE").ok(),
            cliente: caminho("SIXM_CLIENT_DLL"),
            antes: caminho(CLIENTE),
            registro: caminho("SIXM_HOST_LOG"),
            so_a_camada: std::env::var("LARP_MODS_DIR_ONLY").is_ok_and(|v| v.trim() == "1"),
        }
    }

    fn e_sessao(&self) -> bool {
        self.modo.as_deref().is_some_and(|m| ["multiplayer", "coop", "co-op"].iter().any(|k| m.trim().eq_ignore_ascii_case(k)))
    }

    fn o_cliente(&self) -> Option<&Path> {
        let serve = |c: &&PathBuf| {
            c.is_absolute()
                && c.file_name().is_some_and(|n| n.eq_ignore_ascii_case("sixm.dll"))
                && !c.components().any(|p| p.as_os_str().eq_ignore_ascii_case(ADAPTADOR))
                && c.is_file()
        };
        [&self.cliente, &self.antes].into_iter().flatten().find(serve).map(PathBuf::as_path)
    }
}

/// Dá ao programa do jogo o par da sessão. `pastas`: as de mods, na ordem; `camada`: se a primeira é a que o lançador nomeou. Falso: não é uma sessão
/// do FAVELA, e vale o par que o jogador mesmo pôs numa pasta.
pub(super) fn sessao(filho: &mut Command, dito: &Dito, jogo: &Path, pastas: &[PathBuf], camada: bool, registro: &Path) -> std::io::Result<bool> {
    if !dito.e_sessao() {
        return Ok(false);
    }
    let pastas = if dito.so_a_camada && camada { &pastas[..1] } else { pastas };
    let Some(cliente) = dito.o_cliente() else {
        println!("native         online: the launcher named no client (SIXM_CLIENT_DLL); this session starts without other players");
        return Ok(false);
    };
    let Some(ponte) = pastas.iter().find(|p| p.join("sixm_host.dll").is_file()) else {
        println!("native         online: sixm_host.dll is in none of the mods folders; this session starts without other players");
        return Ok(false);
    };
    let ponte = std::path::absolute(ponte)?;
    let registro = dito.registro.clone().unwrap_or_else(|| registro.with_file_name("sixm-host.log"));
    filho
        .env("LARP_GAME_EXE", std::path::absolute(jogo)?)
        .env("LARP_MODS", &ponte)
        .env("TEQUILA_FMP_PAIR", &ponte)
        .env(CLIENTE, cliente)
        .env("SIXM_CLIENT_DLL", cliente)
        .env("SIXM_HOST_LOG", std::path::absolute(registro)?);
    println!("native         online: the session's bridge and client are handed to the game");
    Ok(true)
}

#[cfg(test)]
mod testes {
    use super::*;

    struct Pasta(PathBuf);
    impl Pasta {
        fn nova(nome: &str) -> Self {
            let p = std::env::temp_dir().join(format!("favela-online-{nome}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn com(&self, arquivo: &str) -> PathBuf {
            let p = self.0.join(arquivo);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"x").unwrap();
            p
        }
    }
    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dado(c: &Command, nome: &str) -> Option<PathBuf> {
        c.get_envs().find(|(k, _)| *k == std::ffi::OsStr::new(nome)).and_then(|(_, v)| v.map(PathBuf::from))
    }

    #[test]
    fn a_ponte_na_camada_e_o_cliente_onde_foi_instalado() {
        let p = Pasta::nova("par");
        let ponte = p.com("mods-camada/sixm_host.dll");
        let cliente = p.com("instalação/sixm/sixm.dll");
        let pastas = [p.0.join("mods-camada"), p.0.join("mods")];
        let dito = |modo: &str| Dito { modo: Some(modo.into()), cliente: Some(cliente.clone()), registro: Some(p.0.join("ponte.log")), ..Default::default() };
        for modo in ["multiplayer", "coop"] {
            let mut c = Command::new("x");
            assert!(sessao(&mut c, &dito(modo), &p.0.join("jogo.exe"), &pastas, true, &p.0.join("a-native.log")).unwrap());
            assert_eq!(dado(&c, "TEQUILA_FMP_PAIR").as_deref(), ponte.parent());
            assert_eq!((dado(&c, "SIXM_CLIENT_DLL"), dado(&c, CLIENTE)), (Some(cliente.clone()), Some(cliente.clone())));
            // O registro é o que o lançador lê, e não outro.
            assert_eq!(dado(&c, "SIXM_HOST_LOG"), Some(p.0.join("ponte.log")));
            assert_eq!(dado(&c, "LARP_GAME_EXE"), Some(p.0.join("jogo.exe")));
        }
        let mut c = Command::new("x");
        assert!(!sessao(&mut c, &Dito { modo: None, ..dito("coop") }, &p.0.join("jogo.exe"), &pastas, true, &p.0.join("a.log")).unwrap());
        assert_eq!(c.get_envs().count(), 0, "sem sessão nada muda");
    }

    #[test]
    fn sem_ponte_ou_sem_cliente_nao_ha_par() {
        let p = Pasta::nova("falta");
        let cliente = p.com("sixm/sixm.dll");
        let pastas = [p.0.join("camada"), p.0.join("mods")];
        let mut c = Command::new("x");
        let mut dito = Dito { modo: Some("coop".into()), cliente: Some(cliente), so_a_camada: true, ..Default::default() };
        // A ponte de uma pasta antiga não conta quando o lançador mandou ler só a camada.
        p.com("mods/sixm_host.dll");
        assert!(!sessao(&mut c, &dito, &p.0.join("j.exe"), &pastas, true, &p.0.join("a.log")).unwrap());
        dito.so_a_camada = false;
        assert!(sessao(&mut c, &dito, &p.0.join("j.exe"), &pastas, true, &p.0.join("a.log")).unwrap());
        dito.cliente = Some(p.0.join("sumiu/sixm.dll"));
        assert!(!sessao(&mut Command::new("x"), &dito, &p.0.join("j.exe"), &pastas, true, &p.0.join("a.log")).unwrap());
    }

    #[test]
    fn aberto_de_novo_pelo_menu_o_cliente_e_o_de_antes() {
        let p = Pasta::nova("de-novo");
        let cliente = p.com("sixm/sixm.dll");
        let adaptador = p.com("native/tequila-fmp-v7/abc/sixm.dll");
        p.com("mods/sixm_host.dll");
        let dito = Dito { modo: Some("multiplayer".into()), cliente: Some(adaptador), antes: Some(cliente.clone()), ..Default::default() };
        let mut c = Command::new("x");
        assert!(sessao(&mut c, &dito, &p.0.join("j.exe"), &[p.0.join("mods")], false, &p.0.join("a.log")).unwrap());
        assert_eq!(dado(&c, CLIENTE), Some(cliente));
        assert_eq!(dado(&c, "SIXM_HOST_LOG"), Some(p.0.join("sixm-host.log")));
    }
}
