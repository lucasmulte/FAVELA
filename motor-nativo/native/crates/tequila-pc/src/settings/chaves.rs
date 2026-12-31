//! As chaves e os valores que este programa aceita nos arquivos de ajustes, em JSON, tirados das mesmas tabelas que os leem. O lançador do FAVELA confere
//! com ela o que escreve: `tequila-native chaves` a imprime, e `docs/favela-chaves.json` é a cópia que um teste mantém em dia.
use std::fmt::Write;

use larp_game::settings::SETTINGS;

/// Uma chave de um arquivo.
#[derive(Clone)]
pub(crate) struct Chave {
    pub(crate) chave: &'static str,
    pub(crate) valores: Vec<&'static str>,
    /// A variável que vale antes do arquivo.
    pub(crate) variavel: Option<&'static str>,
    /// Se faz alguma coisa neste programa. (As outras ficam no menu apagadas, com o motivo.)
    pub(crate) funciona: bool,
}

/// `"chave": ...` uma por linha, em ordem de tabela.
fn grupo(fora: &mut String, arquivo: &str, chaves: impl Iterator<Item = (Chave, String)>) {
    let _ = write!(fora, " \"{arquivo}\": [");
    for (i, (c, mais)) in chaves.enumerate() {
        let valores = c.valores.iter().map(|v| texto(v)).collect::<Vec<_>>().join(", ");
        let variavel = c.variavel.map_or("null".to_owned(), texto);
        let _ = write!(fora, "{}\n  {{\"chave\": {}, \"valores\": [{valores}], \"variavel\": {variavel}, \"funciona\": {}{mais}}}", if i > 0 { "," } else { "" }, texto(c.chave), c.funciona);
    }
    fora.push_str("\n ]");
}

fn texto(t: &str) -> String {
    let mut fora = String::from("\"");
    for c in t.chars() {
        match c {
            '"' | '\\' => fora.extend(['\\', c]),
            c if u32::from(c) < 0x20 => _ = write!(fora, "\\u{:04x}", u32::from(c)),
            c => fora.push(c),
        }
    }
    fora + "\""
}

/// `porcento`: aceita também uma porcentagem que não está entre os valores. `so_na_partida`: no arquivo não conta, só pela variável.
pub fn json() -> String {
    let mut fora = String::from("{\n \"versao\": 1,\n");
    let ajustes = SETTINGS.iter().map(|s| {
        let valores = ["default"].into_iter().chain(s.choices.iter().map(|c| c.text)).collect();
        let mais = format!(", \"porcento\": {}, \"so_na_partida\": {}", super::choice(s, "37%").is_some(), s.at_launch());
        (Chave { chave: s.key, valores, variavel: s.env, funciona: true }, mais)
    });
    grupo(&mut fora, "settings.ini", ajustes);
    for (arquivo, chaves) in crate::panels::f1::chaves() {
        fora.push_str(",\n");
        grupo(&mut fora, arquivo, chaves.into_iter().map(|c| (c, String::new())));
    }
    fora + "\n}\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com `FAVELA_ATUALIZA=1` o teste escreve o arquivo de novo.
    #[test]
    fn a_lista_que_o_lancador_le_e_a_deste_programa() {
        let onde = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/favela-chaves.json");
        let agora = json();
        if std::env::var_os("FAVELA_ATUALIZA").is_some() {
            std::fs::write(&onde, &agora).unwrap();
        }
        let guardada = std::fs::read_to_string(&onde).unwrap_or_default().replace('\r', "");
        assert!(guardada == agora, "docs/favela-chaves.json está velho: rode este teste com FAVELA_ATUALIZA=1");
    }

    /// Todo valor da lista é aceito pelo leitor do arquivo, sem aviso.
    #[test]
    fn todo_valor_da_lista_e_aceito() {
        for s in SETTINGS.iter().filter(|s| !super::super::sound::is(s)) {
            for v in s.choices {
                assert!(super::super::choice(s, v.text).is_some(), "{} = {}", s.key, v.text);
            }
        }
        for (arquivo, chaves) in crate::panels::f1::chaves() {
            assert!(!chaves.is_empty() && chaves.iter().all(|c| c.chave != "engine"), "{arquivo}: o motor não se escolhe aqui");
        }
    }
}
