//! A sessão online que o lançador do FAVELA abre: a ponte (`sixm_host.dll`) fica na pasta de mods da partida e o cliente (`sixm.dll`) na pasta em que
//! foi instalado, que o lançador diz em `SIXM_CLIENT_DLL` depois de conferir as somas. `apps/larp/src/native/online.rs` acha os dois e os passa em
//! `TEQUILA_FMP_PAIR` (a pasta da ponte) e em [`CLIENTE`]. Os mods do jogador continuam ligados: isto só cuida do par.
//!
//! Aqui: que par é, e o adaptador (`forward/fmp.rs`, com `forward/favela_sixm.rs`) posto entre a ponte e o cliente. O adaptador só aceita a tabela de
//! funções que conhece (versão 4, 184 bytes), então um pacote nosso mais novo com a mesma tabela não precisa de motor novo.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// O cliente desta sessão, por inteiro.
pub(super) const CLIENTE: &str = "FAVELA_FMP_CLIENTE";
const ENTRADA: &str = "FAVELA_FMP_ENTRADA";
const JOGO: &str = "SIXM_TITLE_BASE";

/// O chat ou um menu do cliente está aberto.
static PRESA: AtomicBool = AtomicBool::new(false);

/// Teclas, mouse e controle são do chat ou do menu da sessão online, e não do jogo.
pub(crate) fn entrada_presa() -> bool {
    PRESA.load(Relaxed)
}

extern "C" fn prende(sim: bool) {
    PRESA.store(sim, Relaxed);
}

/// O cliente que o programa de fora achou, se esta partida é uma sessão nossa.
pub(super) fn cliente() -> Option<PathBuf> {
    crate::online::modo()?;
    std::env::var_os(CLIENTE).map(PathBuf::from).filter(|c| c.is_absolute() && c.is_file())
}

/// Os dois arquivos do par cuja ponte está em `pasta`, na ordem em que são carregados.
pub(super) fn arquivos(pasta: &Path, cliente: Option<PathBuf>) -> Vec<PathBuf> {
    vec![pasta.join(super::FMP_FILES[0]), cliente.unwrap_or_else(|| pasta.join(super::FMP_FILES[1]))]
}

/// `par` é a pasta da ponte de uma sessão nossa. (Quem a escolheu foi o programa de fora, pela ordem das pastas de mods; a deste programa pode ficar
/// longe dele, e então as pastas vistas daqui são outras.)
pub(super) fn e_a_da_sessao(par: &Path) -> bool {
    cliente().is_some() && par.is_absolute() && par.join(super::FMP_FILES[0]).is_file()
}

/// Põe o adaptador entre a ponte e `cliente`, numa cópia que fica em `correr`. `jogo`: onde o jogo está na memória.
pub(super) fn prepara(correr: &Path, cliente: &Path, jogo: usize) -> std::io::Result<()> {
    // (Se algo abaixo falhar, a ponte recebe o cliente direto, como no outro motor.)
    // SAFETY: só Windows, antes de carregar qualquer das duas bibliotecas.
    unsafe {
        std::env::remove_var("TEQUILA_FMP_V7_WORLD");
        std::env::remove_var(ENTRADA);
        std::env::set_var("SIXM_CLIENT_DLL", cliente);
    }
    if cliente.with_file_name("sixm-mods").exists() || std::env::var("TEQUILA_FMP_ADAPTER").as_deref() == Ok("0") {
        tracing::info!("online: sem o adaptador, o cliente fala direto com a ponte");
        return Ok(());
    }
    let adaptador = super::stage_fmp_adapter(correr)?;
    // SAFETY: como acima.
    unsafe {
        std::env::set_var("TEQUILA_FMP_V7_WORLD", "loading");
        std::env::set_var("SIXM_CLIENT_DLL", &adaptador);
        std::env::set_var(ENTRADA, format!("{:#x}", prende as extern "C" fn(bool) as usize));
        if jogo != 0 {
            std::env::set_var(JOGO, format!("{jogo:#x}"));
        }
    }
    tracing::info!("online: o adaptador fica entre a ponte e o cliente do FAVELA");
    Ok(())
}

#[cfg(test)]
#[path = "favela_online_testes.rs"]
mod testes;
