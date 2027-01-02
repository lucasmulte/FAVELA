//! Pontos de restauração dos saves (FAVELA): `FAVELA_PONTOS_DIR\<aaaammdd-hhmmss>\<título>\saves\...`, só com a versão inteira de cada vaga.
//!
//! Um ponto é feito antes de o jogo ler qualquer save, a cada save quando o último ponto já tem cinco minutos, e no fim. Nenhum é repetido: igual ao
//! último, não se faz outro. A pasta é a mesma do motor de reserva e do lançador, e o formato também (`favela-backup.json` ao lado), então o que o
//! lançador restaura de um ele restaura do outro. Ela nunca fica dentro da pasta de dados. O que falha vira uma linha no log, e o jogo abre.
//!
//! Sem `FAVELA_PONTOS_DIR` nada disto acontece. Veio do `saveinfo.rs` do Motor FAVELA (GPL-3.0-or-later).
use std::collections::BTreeMap;
use std::io::Result as Io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::antigas::no_pc;
use super::saves;
use super::tasks::lock;

const PASTA: &str = "FAVELA_PONTOS_DIR";
/// De quanto em quanto tempo, no máximo, um save vira ponto durante a partida.
const CADA: Duration = Duration::from_secs(300);
/// Quantos ficam, os mais novos, e de quantos dias fica também o mais novo de cada um.
const FICAM: usize = 24;
const DIAS: i64 = 14;

struct Estado {
    /// `<dados>\<título>`, com os `saves` e os `profiles`.
    dados: PathBuf,
    pontos: PathBuf,
    /// Há save que nenhum ponto tem.
    novo: bool,
    ultimo: Option<Instant>,
}
static ESTADO: Mutex<Option<Estado>> = Mutex::new(None);

/// Antes de o jogo ler os saves de `dados`, e com a trava deles na mão.
pub(crate) fn ao_abrir(dados: &Path) {
    let Some(pontos) = std::env::var_os(PASTA).filter(|v| !v.is_empty()).map(PathBuf::from) else { return };
    if crate::scene::bench::runs() || crate::scene::ferramenta::asked() {
        tracing::info!("saves: a medida usa uma cópia dos saves, sem ponto de restauração");
        return;
    }
    let raiz = dados.parent().unwrap_or(dados);
    if dentro(&pontos, raiz) {
        tracing::warn!("saves: a pasta dos pontos ({}) está dentro da pasta de dados: nenhum ponto é feito", pontos.display());
        return;
    }
    let mut estado = Estado { dados: dados.to_owned(), pontos, novo: true, ultimo: None };
    estado.faz("antes da partida");
    *lock(&ESTADO) = Some(estado);
}

/// Se os pontos são feitos nesta partida, ou se ela é uma medida com uma cópia dos saves: nos dois casos ninguém mais precisa copiá-los.
pub(crate) fn liga() -> bool {
    lock(&ESTADO).is_some() || crate::scene::bench::runs() || crate::scene::ferramenta::asked()
}

/// Um save acabou de ficar inteiro no disco.
pub(super) fn salvou() {
    if let Some(estado) = &mut *lock(&ESTADO) {
        estado.novo = true;
        if estado.ultimo.is_none_or(|quando| quando.elapsed() >= CADA) {
            estado.faz("save novo, e cinco minutos desde o último");
        }
    }
}

/// O jogo termina, e o que ele mandou salvar já está no disco.
pub(super) fn no_fim() {
    if let Some(estado) = &mut *lock(&ESTADO)
        && estado.novo
    {
        estado.faz("fim da partida");
    }
}

impl Estado {
    fn faz(&mut self, porque: &str) {
        match ponto(&self.dados, &self.pontos, agora()) {
            Ok(feito) => {
                match feito {
                    Feito::Ponto { nome, arquivos, bytes } => {
                        tracing::info!("saves: ponto de restauração {nome} ({porque}): {arquivos} arquivos, {bytes} bytes, em {}", self.pontos.display());
                        poda(&self.pontos, agora());
                    }
                    Feito::Igual(nome) => tracing::info!("saves: nada mudou desde o ponto de restauração {nome}"),
                    // (O primeiro save faz o primeiro ponto.)
                    Feito::SemSaves => return,
                }
                self.novo = false;
                self.ultimo = Some(Instant::now());
            }
            Err(e) => tracing::warn!("saves: ponto de restauração não feito ({porque}), em {}: {e}", self.pontos.display()),
        }
    }
}

enum Feito {
    Ponto { nome: String, arquivos: usize, bytes: u64 },
    Igual(String),
    SemSaves,
}

/// Cada arquivo que um ponto dos saves de `dados` tem, pelo caminho dentro da pasta do título, e onde ele está agora.
fn arquivos(dados: &Path) -> Io<BTreeMap<PathBuf, PathBuf>> {
    let mut de = vec![PathBuf::new()];
    // (Cada perfil tem os seus. O da medida não é do jogador.)
    let medida = crate::player::profiles::benchmark().id;
    for perfil in pastas(&dados.join("profiles"))?.into_iter().filter(|perfil| *perfil != medida) {
        de.push(Path::new("profiles").join(perfil));
    }
    let mut todos = BTreeMap::new();
    for perfil in de {
        for versao in saves::inteiras(&dados.join(&perfil).join("saves"))? {
            let dentro = versao.strip_prefix(dados).map_err(std::io::Error::other)?;
            for entrada in std::fs::read_dir(&versao)? {
                let entrada = entrada?;
                if entrada.file_type()?.is_file() {
                    todos.insert(dentro.join(entrada.file_name()), entrada.path());
                }
            }
        }
    }
    Ok(todos)
}

/// Um ponto dos saves de `dados` em `pontos`: montado como `<nome>.new`, e com o nome dele só quando está inteiro.
fn ponto(dados: &Path, pontos: &Path, segundos: i64) -> Io<Feito> {
    let titulo = dados.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
    let arquivos = arquivos(dados)?;
    if arquivos.is_empty() {
        return Ok(Feito::SemSaves);
    }
    if let Some(ultimo) = nomes(pontos).into_iter().next()
        && igual(&pontos.join(&ultimo).join(titulo), &arquivos)
    {
        return Ok(Feito::Igual(ultimo));
    }
    std::fs::create_dir_all(pontos)?;
    let base = nome(segundos);
    let livre = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|nome| !pontos.join(nome).exists());
    let nome = livre.unwrap_or(base);
    let montado = pontos.join(format!("{nome}.new"));
    let _ = std::fs::remove_dir_all(&montado);
    let monta = || -> Io<u64> {
        let mut bytes = 0;
        for (dentro, de) in &arquivos {
            let para = montado.join(titulo).join(dentro);
            std::fs::create_dir_all(para.parent().unwrap_or(&montado))?;
            // (O arquivo de uma versão nunca muda: basta mais um nome para os mesmos bytes. Nem todo disco sabe fazer isso.)
            std::fs::hard_link(de, &para).or_else(|_| std::fs::copy(de, &para).map(drop))?;
            bytes += std::fs::metadata(&para)?.len();
        }
        std::fs::write(montado.join("favela-backup.json"), cartao(&pontos.join(&nome), segundos, arquivos.len(), bytes, dados.parent().unwrap_or(dados)))?;
        std::fs::rename(&montado, pontos.join(&nome))?;
        Ok(bytes)
    };
    match monta() {
        Ok(bytes) => Ok(Feito::Ponto { arquivos: arquivos.len(), bytes, nome }),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&montado);
            Err(e)
        }
    }
}

/// Se o ponto em `titulo` (a pasta do título dentro dele) tem os mesmos arquivos, com os mesmos bytes.
fn igual(titulo: &Path, arquivos: &BTreeMap<PathBuf, PathBuf>) -> bool {
    fn junta(pasta: &Path, de: &Path, todos: &mut Vec<PathBuf>) -> Io<()> {
        for entrada in std::fs::read_dir(pasta)? {
            let entrada = entrada?;
            if entrada.file_type()?.is_dir() {
                junta(&entrada.path(), de, todos)?;
            } else {
                todos.extend(entrada.path().strip_prefix(de).map(Path::to_owned));
            }
        }
        Ok(())
    }
    let mut tem = Vec::new();
    if junta(titulo, titulo, &mut tem).is_err() {
        return false;
    }
    tem.sort();
    let mesmos = |dentro: &PathBuf, agora: &PathBuf| -> Io<bool> {
        let (la, aqui) = (titulo.join(dentro), agora);
        let (a, b) = (std::fs::metadata(&la)?, std::fs::metadata(aqui)?);
        // (Mesmo tamanho e mesma hora: é o mesmo arquivo com dois nomes, ou a cópia dele.)
        Ok(a.len() == b.len() && (a.modified()? == b.modified()? || std::fs::read(la)? == std::fs::read(aqui)?))
    };
    tem.iter().eq(arquivos.keys()) && arquivos.iter().all(|(dentro, agora)| mesmos(dentro, agora).unwrap_or(false))
}

/// O `favela-backup.json` que o lançador lê.
fn cartao(pasta: &Path, segundos: i64, arquivos: usize, bytes: u64, origem: &Path) -> String {
    let ([ano, mes, dia, hora, min, seg], adiante) = no_pc(segundos);
    let (sinal, fora) = (if adiante < 0 { '-' } else { '+' }, adiante.abs());
    let texto = |t: &Path| format!("\"{}\"", t.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""));
    format!(
        "{{\n  \"Folder\": {},\n  \"When\": \"{ano:04}-{mes:02}-{dia:02}T{hora:02}:{min:02}:{seg:02}{sinal}{:02}:{:02}\",\n  \"Reason\": \"ponto\",\n  \"Files\": {arquivos},\n  \"Bytes\": {bytes},\n  \"Origin\": {},\n  \"Order\": {segundos},\n  \"Automatic\": false\n}}",
        texto(pasta),
        fora / 60,
        fora % 60,
        texto(origem),
    )
}

// ---- Os nomes, e quais ficam -------------------------------------------------------------------------------------------------------------

fn agora() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64
}

/// `aaaammdd-hhmmss` no relógio do PC.
fn nome(segundos: i64) -> String {
    let [ano, mes, dia, hora, min, seg] = no_pc(segundos).0;
    format!("{ano:04}{mes:02}{dia:02}-{hora:02}{min:02}{seg:02}")
}

/// O dia (desde 1970) no nome de um ponto; nada, se não é nome de ponto.
fn dia(nome: &str) -> Option<i64> {
    let inicio = nome.get(..15)?;
    if !inicio.bytes().enumerate().all(|(i, b)| if i == 8 { b == b'-' } else { b.is_ascii_digit() }) {
        return None;
    }
    let n = |r: std::ops::Range<usize>| inicio[r].parse::<i64>().ok();
    let (ano, mes, dia) = (n(0..4)?, n(4..6)?, n(6..8)?);
    let y = ano - i64::from(mes <= 2);
    let (era, mp) = (y.div_euclid(400), if mes > 2 { mes - 3 } else { mes + 9 });
    let yoe = y - era * 400;
    Some(era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + dia - 1 - 719_468)
}

fn pastas(em: &Path) -> Io<Vec<String>> {
    match std::fs::read_dir(em) {
        Ok(todas) => Ok(todas.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Os pontos em `pontos`, do mais novo para o mais velho.
fn nomes(pontos: &Path) -> Vec<String> {
    let mut todos: Vec<_> = pastas(pontos).unwrap_or_default().into_iter().filter(|nome| dia(nome).is_some() && !nome.ends_with(".new")).collect();
    todos.sort_unstable_by(|a, b| b.cmp(a));
    todos
}

/// Dos pontos (do mais novo para o mais velho), os que saem: ficam os [`FICAM`] mais novos, e o mais novo de cada um dos últimos [`DIAS`] dias.
fn saem(nomes: &[String], hoje: i64) -> Vec<&String> {
    let mut vistos = Vec::new();
    let sai = |(i, nome): (usize, &String)| {
        let dia = dia(nome)?;
        let primeiro = hoje - dia < DIAS && !vistos.contains(&dia);
        vistos.push(dia);
        (i >= FICAM && !primeiro).then_some(i)
    };
    nomes.iter().enumerate().filter_map(sai).map(|i| &nomes[i]).collect()
}

fn poda(pontos: &Path, segundos: i64) {
    // (O resto de um ponto que não terminou.)
    for sobra in pastas(pontos).unwrap_or_default().iter().filter(|nome| nome.ends_with(".new") && dia(nome).is_some()) {
        let _ = std::fs::remove_dir_all(pontos.join(sobra));
    }
    let hoje = (segundos + no_pc(segundos).1 * 60).div_euclid(86_400);
    for nome in saem(&nomes(pontos), hoje) {
        match std::fs::remove_dir_all(pontos.join(nome)) {
            Ok(()) => tracing::info!("saves: o ponto de restauração {nome} saiu (já há mais novos)"),
            Err(e) => tracing::warn!("saves: o ponto de restauração {nome} não saiu: {e}"),
        }
    }
}

/// Se `de` é `em` ou está dentro dela.
fn dentro(de: &Path, em: &Path) -> bool {
    let plano = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_owned()).to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let (de, em) = (plano(de), plano(em));
    de == em || de.starts_with(&format!("{em}\\"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Pasta(PathBuf);
    impl Pasta {
        fn nova(nome: &str) -> Pasta {
            let pasta = std::env::temp_dir().join(format!("favela-pontos-{nome}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&pasta);
            std::fs::create_dir_all(&pasta).unwrap();
            Pasta(pasta)
        }
    }
    impl Drop for Pasta {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn o_ponto_tem_so_as_versoes_inteiras_e_nao_se_repete() {
        let pasta = Pasta::nova("faz");
        let (dados, pontos) = (pasta.0.join("data/7952987A"), pasta.0.join("pontos"));
        assert!(matches!(ponto(&dados, &pontos, 0).unwrap(), Feito::SemSaves));
        assert!(!pontos.exists(), "sem saves não nasce nem a pasta");
        let raiz = dados.join("saves/0009000000000001/config");
        saves::tests::salva(&raiz, "SARC0000", b"um");
        saves::tests::salva(&raiz, "SARC0000", b"dois");
        saves::tests::salva(&dados.join("profiles/p2/saves/0009000000000001/config"), "SARC0000", b"outro");
        // (Uma pela metade, e o que não é vaga.)
        std::fs::create_dir_all(raiz.join("SARC0000~pela-metade")).unwrap();
        let Feito::Ponto { nome, .. } = ponto(&dados, &pontos, 1_796_747_999).unwrap() else { panic!("um ponto") };
        assert_eq!(nome, super::nome(1_796_747_999));
        let titulo = pontos.join(&nome).join("7952987A");
        let achadas = saves::inteiras(&titulo.join("saves")).unwrap();
        assert_eq!(achadas.len(), 1);
        assert!(achadas[0].ends_with("v2") && std::fs::read(achadas[0].join("0")).unwrap() == b"dois");
        assert_eq!(std::fs::read_dir(achadas[0].parent().unwrap()).unwrap().count(), 1, "só a versão que vale");
        assert_eq!(saves::inteiras(&titulo.join("profiles/p2/saves")).unwrap().len(), 1);
        let cartao = std::fs::read_to_string(pontos.join(&nome).join("favela-backup.json")).unwrap();
        assert!(cartao.contains("\"Reason\": \"ponto\"") && cartao.contains("\"Order\": 1796747999") && cartao.contains("\\\\data\""), "{cartao}");
        assert!(matches!(ponto(&dados, &pontos, 1_796_748_100).unwrap(), Feito::Igual(n) if n == nome));
        saves::tests::salva(&raiz, "SARC0000", b"tres");
        assert!(matches!(ponto(&dados, &pontos, 1_796_748_100).unwrap(), Feito::Ponto { .. }));
        assert_eq!(nomes(&pontos).len(), 2);
        // O que o jogo faz depois não mexe no ponto.
        assert_eq!(std::fs::read(achadas[0].join("0")).unwrap(), b"dois");
    }

    #[test]
    fn ficam_os_mais_novos_e_um_de_cada_dia() {
        let mut todos: Vec<String> = (0..30).map(|n| format!("20261230-12{:02}00", 59 - n)).collect();
        todos.push("20261229-100000".into());
        todos.push("20261229-090000".into());
        todos.push("20261201-090000".into());
        let hoje = dia("20261230-000000").unwrap();
        assert_eq!(hoje, 20_817);
        let saem = saem(&todos, hoje);
        assert_eq!(saem.len(), 6 + 2);
        assert!(!saem.contains(&&"20261229-100000".to_owned()) && saem.contains(&&"20261229-090000".to_owned()) && saem.contains(&&"20261201-090000".to_owned()));
        assert!(dia("minha pasta").is_none() && dia("20261230_120000").is_none());
    }

    #[test]
    fn a_pasta_dos_pontos_nao_fica_nos_dados() {
        assert!(dentro(Path::new(r"C:\Dados\pontos"), Path::new(r"c:\dados")) && dentro(Path::new(r"C:\Dados\"), Path::new(r"c:\dados")));
        assert!(!dentro(Path::new(r"C:\Dados2\pontos"), Path::new(r"c:\dados")));
    }
}
