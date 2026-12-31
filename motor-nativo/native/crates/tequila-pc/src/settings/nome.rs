//! O nome do arquivo de ajustes (FAVELA). O motor de reserva e este têm escolhas diferentes, e as de um não podem estragar as do outro: o lançador
//! dá um arquivo a cada um, na mesma pasta, com `LARP_SETTINGS_NAME` (só o nome, sem pasta). Sem a variável é `settings.ini`, como sempre.
use std::sync::OnceLock;

const NOME: &str = "LARP_SETTINGS_NAME";
const DE_SEMPRE: &str = "settings.ini";

/// O arquivo de ajustes desta partida, dentro da pasta do título.
pub(crate) fn file_name() -> &'static str {
    static QUAL: OnceLock<String> = OnceLock::new();
    QUAL.get_or_init(|| escolhido(std::env::var(NOME).ok().as_deref()).to_owned())
}

/// Só um nome serve: um caminho poderia sair da pasta do título.
fn escolhido(pedido: Option<&str>) -> &str {
    let nome = pedido.map_or("", str::trim);
    let serve = !nome.is_empty() && !nome.contains(['/', '\\', ':']) && !nome.trim_matches('.').is_empty() && !nome.chars().any(char::is_control);
    if serve { nome } else { DE_SEMPRE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_um_nome_serve() {
        assert_eq!(escolhido(Some(" settings-nativo.ini ")), "settings-nativo.ini");
        for pedido in [None, Some(""), Some("  "), Some(".."), Some(r"..\settings.ini"), Some("pasta/settings.ini"), Some("C:x.ini")] {
            assert_eq!(escolhido(pedido), DE_SEMPRE, "{pedido:?}");
        }
    }

    /// Quem abre o arquivo pergunta aqui pelo nome: fora dos testes, ninguém junta `settings.ini` a uma pasta por conta própria.
    /// (Só o idioma, que lê de propósito o arquivo do lançador, como reserva.)
    #[test]
    fn ninguem_abre_o_arquivo_de_sempre_por_conta_propria() {
        fn olha(pasta: &std::path::Path, achados: &mut Vec<String>) {
            for entrada in std::fs::read_dir(pasta).unwrap().flatten() {
                let caminho = entrada.path();
                let nome = entrada.file_name().to_string_lossy().into_owned();
                if caminho.is_dir() {
                    olha(&caminho, achados);
                } else if nome.ends_with(".rs") && !nome.contains("tests") && !nome.contains("testes") {
                    let texto = std::fs::read_to_string(&caminho).unwrap();
                    let codigo = texto.split("#[cfg(test)]\nmod ").next().unwrap().replace("\r\n", "\n");
                    let codigo = codigo.split("#[cfg(test)]\nmod ").next().unwrap();
                    // (Um teste solto no meio do arquivo, até a chave que o fecha.)
                    let mut em_teste = false;
                    for linha in codigo.lines() {
                        em_teste = linha == "#[test]" || em_teste && !linha.starts_with('}');
                        if !em_teste && linha.contains("join(\"settings.ini") && !linha.contains("funcoes::idioma::begins(") {
                            achados.push(format!("{nome}: {}", linha.trim()));
                        }
                    }
                }
            }
        }
        let mut achados = Vec::new();
        olha(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut achados);
        assert!(achados.is_empty(), "{achados:#?}");
    }
}
