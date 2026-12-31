//! Escolhas dos painéis do FAVELA que não são opções do desenho, na seção em que o lançador as escreve.

const SECAO: &str = "painel";

/// Guarda `chave = valor` no arquivo de ajustes do jogador; o resto do arquivo fica como está.
pub(crate) fn guarda_do_painel(chave: &str, valor: &str) -> Result<(), String> {
    let caminho = super::state().as_ref().map(|s| s.path.clone()).ok_or("there are no settings")?;
    let _um = super::one_writes();
    super::keep_line(&caminho, chave, valor, SECAO).map_err(|e| format!("it counts until the game ends; it is not kept: {e}"))
}

/// O que o arquivo de ajustes diz de `chave`, sem comentário; o lançador pode ter escrito.
pub(crate) fn do_painel(chave: &str) -> Option<String> {
    let caminho = super::state().as_ref().map(|s| s.path.clone())?;
    valor_em(&super::read(&caminho).ok()??, chave)
}

fn valor_em(texto: &str, chave: &str) -> Option<String> {
    super::file::File::parse(texto).entries().filter(|e| e.key == chave).last().map(|e| e.value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_linha_do_lancador_e_lida_e_trocada_no_lugar() {
        let pasta = std::env::temp_dir().join(format!("favela-painel-{}", std::process::id()));
        std::fs::create_dir_all(&pasta).unwrap();
        let arquivo = pasta.join("settings.ini");
        std::fs::write(&arquivo, "[picture]\r\nupscaler = dlss\r\n\r\n[painel]\r\nonline_ping = off ; meu\r\n").unwrap();
        let ler = || super::super::read(&arquivo).unwrap().unwrap();
        assert_eq!(valor_em(&ler(), "online_ping").as_deref(), Some("off"));
        super::super::keep_line(&arquivo, "online_ping", "on", SECAO).unwrap();
        let depois = ler();
        assert_eq!((valor_em(&depois, "online_ping").as_deref(), valor_em(&depois, "upscaler").as_deref()), (Some("on"), Some("dlss")));
        assert_eq!(depois.matches("online_ping").count(), 1);
        assert_eq!(valor_em("; online_ping = on\n", "online_ping"), None);
        std::fs::remove_dir_all(&pasta).unwrap();
    }
}
