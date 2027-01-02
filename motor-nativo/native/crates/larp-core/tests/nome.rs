//! O jogador só vê o nome deste motor: nenhum texto das treze línguas nem do código diz o nome do projeto de onde ele veio. Ficam os créditos, as
//! variáveis e o que outros programas leem (a lista abaixo diz cada um).
use std::path::{Path, PathBuf};

use larp_core::marca::marca;

/// O arquivo e o que nele pode ficar, e por quê.
const FICAM: &[(&str, &str)] = &[
    // Créditos.
    ("studio.rs", "Tequila-FPS (GPL-3.0-or-later)"),
    ("studio.rs", "git.gtahub.st/trustno1/tequila"),
    ("apps/larp/src/main.rs", "built on Tequila / VODKA / larp"),
    // Quem troca o nome.
    ("larp-core/src/marca.rs", ""),
    ("favela/textos.rs", ""),
    // O que se lê também de arquivos feitos por outras versões.
    ("keybinds.rs", "tequila: {darner}"),
    ("keybinds.rs", "tequila = {darner}"),
    ("share.rs", "[tequila-settings]"),
    // O programa de linha de comando de quem mexe nos mods; não vai com o jogo.
    ("larp-modman/src/main.rs", "tequila-mods"),
    // Ferramentas que não vão no pacote: a que arruma mods e a que lê o diário de uma partida, que se chama assim.
    ("crates/tequila-modtool/src", ""),
    ("crates/tequila-journal/src", "tequila-journal"),
    // Uma biblioteca que não oferecemos, e que só conhece quem a chama por esse nome.
    ("crates/tequila-anr/src", ""),
    // O começo de uma soma que dá nome a arquivos guardados: outro texto, outros arquivos. Ninguém lê.
    ("render/gdeflate_mod_guard.rs", "Tequila GDeflate mod order v1"),
    ("system/pools.rs", "Tequila texture file v1"),
    // Nomes de linhas de execução.
    ("tequila-sound/src", "tequila sound"),
];

fn raiz() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(3).unwrap().to_owned()
}

/// Se o texto diz o nome a quem o lê. Um nome de variável, de arquivo ou de função não é texto.
fn diz(texto: &str) -> bool {
    let depois = |nome: &str, segue: &dyn Fn(char) -> bool| texto.match_indices(nome).any(|(i, _)| !texto[i + nome.len()..].chars().next().is_some_and(segue));
    depois("Tequila", &|c| c.is_ascii_uppercase())
        || depois("TEQUILA", &|c| c == '_' || c == '-' && texto.contains("TEQUILA-BUILD-ID"))
        || depois("Darner", &|_| false)
        || (texto.contains(' ') && depois("tequila", &|c| c == '_'))
}

/// Os textos entre aspas de um arquivo, com a linha de cada um: sem os comentários e, no código, sem os atributos `reason` e os testes do fim.
fn textos(fonte: &str) -> Vec<(usize, String)> {
    let b = fonte.as_bytes();
    let (mut i, mut linha, mut fora) = (0, 1, Vec::new());
    while i < b.len() {
        match b[i] {
            b'\n' => (linha, i) = (linha + 1, i + 1),
            b'/' if b.get(i + 1) == Some(&b'/') => i = fonte[i..].find('\n').map_or(b.len(), |n| i + n),
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let fim = fonte[i..].find("*/").map_or(b.len(), |n| i + n + 2);
                linha += fonte[i..fim].matches('\n').count();
                i = fim;
            }
            // (Um caractere entre aspas simples, e não o nome de um tempo de vida.)
            b'\'' if b.get(i + 1) == Some(&b'\\') => i = fonte[i + 3..].find('\'').map_or(b.len(), |n| i + 4 + n),
            b'\'' if fonte[i + 1..].chars().nth(1) == Some('\'') => i += 2 + fonte[i + 1..].chars().next().map_or(0, char::len_utf8),
            b'"' => {
                let cru = fonte[..i].bytes().rev().take_while(|c| *c == b'#').count();
                let cru = fonte[..i - cru].ends_with('r').then_some(cru);
                let (de, comeca) = (i + 1, linha);
                i += 1;
                let fecha = format!("\"{}", "#".repeat(cru.unwrap_or(0)));
                while i < b.len() && !fonte.as_bytes()[i..].starts_with(fecha.as_bytes()) {
                    i += if b[i] == b'\\' && cru.is_none() { 2 } else { 1 };
                }
                let texto = String::from_utf8_lossy(&b[de..i.min(b.len())]).into_owned();
                linha += texto.matches('\n').count();
                i += fecha.len();
                if !["reason =", "ignore ="].iter().any(|a| fonte[..de - 1].trim_end().ends_with(a)) {
                    fora.push((comeca, texto));
                }
            }
            _ => i += 1,
        }
    }
    fora
}

fn arquivos(pasta: &Path, fim: &str, fora: &mut Vec<PathBuf>) {
    for item in std::fs::read_dir(pasta).into_iter().flatten().flatten() {
        let (caminho, nome) = (item.path(), item.file_name().to_string_lossy().into_owned());
        if caminho.is_dir() {
            if !["target", "tests", "benches"].contains(&nome.as_str()) {
                arquivos(&caminho, fim, fora);
            }
        } else if nome.ends_with(fim) && !nome.ends_with("tests.rs") && !nome.ends_with("testes.rs") {
            fora.push(caminho);
        }
    }
}

#[test]
fn o_codigo_nao_diz_o_nome_do_projeto_de_onde_veio() {
    let raiz = raiz();
    let mut fontes = Vec::new();
    for pasta in ["native/crates", "native/apps", "apps", "crates"] {
        arquivos(&raiz.join(pasta), ".rs", &mut fontes);
    }
    assert!(fontes.len() > 300, "só {} arquivos em {}", fontes.len(), raiz.display());
    let mut achados = Vec::new();
    for arquivo in fontes {
        let nome = arquivo.strip_prefix(&raiz).unwrap().to_string_lossy().replace('\\', "/");
        let fonte = std::fs::read_to_string(&arquivo).unwrap().replace("\r\n", "\n");
        // (Os testes ficam no fim.)
        let fonte = fonte.find("#[cfg(test)]\nmod ").filter(|&at| fonte[at..].lines().nth(1).is_some_and(|l| l.ends_with('{'))).map_or(&*fonte, |at| &fonte[..at]);
        for (linha, texto) in textos(fonte) {
            let fica = FICAM.iter().any(|(onde, o_que)| nome.contains(onde) && texto.contains(o_que));
            if diz(&texto) && !fica {
                achados.push(format!("{nome}:{linha}: {texto}"));
            }
        }
    }
    assert!(achados.is_empty(), "{} textos dizem o nome antigo:\n{}", achados.len(), achados.join("\n"));
}

#[test]
fn as_treze_linguas_dizem_o_nome_deste_motor() {
    let mut linguas = Vec::new();
    arquivos(&raiz().join("native/locales"), ".json", &mut linguas);
    assert_eq!(linguas.len(), 13);
    let mut achados = Vec::new();
    for lingua in linguas {
        for linha in std::fs::read_to_string(&lingua).unwrap().lines() {
            let Some((_, texto)) = linha.split_once("\": \"") else { continue };
            // (Só o que muda o sentido aqui: a barra e as aspas.)
            let texto = marca(&texto.trim_end_matches([',', '"']).replace("\\\\", "\\").replace("\\\"", "\""));
            let sem_variaveis = texto.replace("TEQUILA_", "").to_lowercase();
            if sem_variaveis.contains("tequila") || sem_variaveis.contains("darner") {
                achados.push(format!("{}: {texto}", lingua.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    assert!(achados.is_empty(), "{}", achados.join("\n"));
}

#[test]
fn as_palavras_do_menu_nao_dizem_o_nome_antigo() {
    let mut listas = Vec::new();
    arquivos(&raiz().join("native/crates/tequila-pc/src/panels/f1/favela/textos"), ".txt", &mut listas);
    assert!(listas.len() >= 13);
    for lista in listas {
        for linha in std::fs::read_to_string(&lista).unwrap().lines().filter(|l| !l.starts_with('#')) {
            let texto = linha.split_once(" = ").map_or("", |(_, texto)| texto).to_lowercase();
            assert!(!texto.contains("tequila") && !texto.contains("darner"), "{}: {linha}", lista.display());
        }
    }
}

#[test]
fn a_busca_ve_um_texto_e_nao_um_comentario() {
    let fonte = "// \"Tequila\"\nlet a = '\"'; let b = \"Hi \\\" Tequila\"; /* Tequila */ let c = r#\"a \" Darner\"#;\n#[allow(x, reason = \"Tequila\")] let d = \"TEQUILA_HOME\"; let e = \"tequila\";";
    let achados: Vec<_> = textos(fonte).into_iter().filter(|(_, t)| diz(t)).collect();
    assert_eq!(achados, [(2, "Hi \\\" Tequila".to_owned()), (2, "a \" Darner".to_owned())]);
}
