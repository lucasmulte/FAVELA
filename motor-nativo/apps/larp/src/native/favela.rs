//! O que o Motor FAVELA combina com o lançador dele (contrato entre os dois, de 30/12/2026): por que o jogo não pode abrir neste PC, dito em uma linha
//! e no código de saída; a pausa do preparo; e o comando `estado`, que só lê e diz se está tudo pronto.
//!
//! ```text
//! RECUSA 81 rebar<TAB>detail, in English, on one line
//! PREPARO parado 1234/5678
//! ```
//!
//! O texto para o jogador é do lançador. Aqui não há outro motor para abrir no lugar: quem decide isso é ele, pelo código.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};

use anyhow::Result;

use super::making;

/// Por que o jogo não abre, com o código de saída de cada um.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub(super) enum Motivo {
    /// A placa não tem um recurso, e nenhum ajuste traz.
    Placa = 80,
    /// O Resizable BAR está desligado.
    Rebar = 81,
    /// O Windows é anterior ao que dá essa memória por si.
    Windows = 82,
    /// Falta algo que um driver novo pode trazer, ou a placa não respondeu.
    Driver = 83,
    /// O arquivo do jogo não é o da versão conhecida.
    Jogo = 84,
    /// Falta preparar.
    Preparo = 85,
    /// Falta espaço no disco.
    Espaco = 86,
    /// Um arquivo do pacote falta ou está estragado.
    Peca = 87,
    /// Outro jogo está aberto com estes saves.
    Aberto = 88,
    /// Fechou antes de o jogo começar.
    Inicio = 89,
    /// O preparo parou por um erro.
    ErroPreparo = 90,
    /// O jogador parou o preparo.
    Parado = 91,
    /// O processador não tem o que o motor usa.
    Processador = 92,
}

impl Motivo {
    const TODOS: [Motivo; 13] = [
        Motivo::Placa,
        Motivo::Rebar,
        Motivo::Windows,
        Motivo::Driver,
        Motivo::Jogo,
        Motivo::Preparo,
        Motivo::Espaco,
        Motivo::Peca,
        Motivo::Aberto,
        Motivo::Inicio,
        Motivo::ErroPreparo,
        Motivo::Parado,
        Motivo::Processador,
    ];

    pub(super) fn codigo(self) -> i32 {
        self as u16 as i32
    }

    pub(super) fn de(codigo: i32) -> Option<Motivo> {
        Motivo::TODOS.into_iter().find(|m| m.codigo() == codigo)
    }

    fn chave(self) -> &'static str {
        match self {
            Motivo::Placa => "placa",
            Motivo::Rebar => "rebar",
            Motivo::Windows => "windows",
            Motivo::Driver => "driver",
            Motivo::Jogo => "jogo",
            Motivo::Preparo => "preparo",
            Motivo::Espaco => "espaco",
            Motivo::Peca => "peca",
            Motivo::Aberto => "aberto",
            Motivo::Inicio => "inicio",
            Motivo::ErroPreparo => "erro-preparo",
            Motivo::Parado => "parado",
            Motivo::Processador => "processador",
        }
    }
}

/// Um erro que já sabe o código dele. Vai por dentro de um `anyhow::Error`, como os outros.
#[derive(Clone, Debug)]
pub(super) struct Recusa {
    pub(super) motivo: Motivo,
    pub(super) detalhe: String,
    /// Os recursos que a placa não tem, pelos nomes do contrato; e o que se sabe dela.
    pub(super) falta: Vec<String>,
    pub(super) placa: String,
    pub(super) driver: String,
}

impl Recusa {
    pub(super) fn nova(motivo: Motivo, detalhe: impl Into<String>) -> Recusa {
        Recusa { motivo, detalhe: detalhe.into(), falta: Vec::new(), placa: String::new(), driver: String::new() }
    }

    /// O que o processo que pergunta à placa diz numa linha só dele; [`Self::ouvida`] lê. O detalhe vai na de sempre.
    pub(super) fn dita(&self) -> String {
        format!("{CODIGO}{}\t{}\t{}\t{}", self.motivo.codigo(), self.falta.join(","), uma_linha(&self.placa), uma_linha(&self.driver))
    }

    pub(super) fn ouvida(disse: &str) -> Option<Recusa> {
        let linha = disse.lines().find_map(|linha| linha.strip_prefix(CODIGO))?;
        let mut partes = linha.split('\t');
        let motivo = Motivo::de(partes.next()?.trim().parse().ok()?)?;
        let falta = partes.next()?.split(',').filter(|f| !f.is_empty()).map(str::to_owned).collect();
        Some(Recusa { falta, placa: partes.next()?.to_owned(), driver: partes.next()?.trim().to_owned(), ..Recusa::nova(motivo, "") })
    }

    fn linha(&self) -> String {
        format!("RECUSA {} {}\t{}", self.motivo.codigo(), self.motivo.chave(), uma_linha(&self.detalhe))
    }
}

impl std::fmt::Display for Recusa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.detalhe)
    }
}
impl std::error::Error for Recusa {}

fn uma_linha(texto: &str) -> String {
    texto.split(['\r', '\n', '\t']).map(str::trim).filter(|parte| !parte.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Um erro com este motivo, a não ser que ele já tenha um. Disco cheio é sempre [`Motivo::Espaco`].
pub(super) fn com(motivo: Motivo) -> impl Fn(anyhow::Error) -> anyhow::Error {
    move |erro| if erro.downcast_ref::<Recusa>().is_some() { erro } else { Recusa::nova(motivo_de(&erro, motivo), format!("{erro:#}")).into() }
}

fn motivo_de(erro: &anyhow::Error, senao: Motivo) -> Motivo {
    let cheio = || erro.chain().filter_map(|e| e.downcast_ref::<std::io::Error>()).any(|e| e.kind() == std::io::ErrorKind::StorageFull);
    erro.downcast_ref::<Recusa>().map_or_else(|| if cheio() { Motivo::Espaco } else { senao }, |r| r.motivo)
}

/// Diz por que não abre, e dá o código de saída.
pub(super) fn recusa(erro: anyhow::Error, senao: Motivo) -> i32 {
    let erro = com(senao)(erro);
    let recusa = erro.downcast_ref::<Recusa>().cloned().unwrap_or_else(|| Recusa::nova(senao, erro.to_string()));
    if recusa.motivo == Motivo::Parado {
        let (feito, total) = super::window::far();
        println!("PREPARO parado {feito}/{total}");
    }
    println!("{}", recusa.linha());
    recusa.motivo.codigo()
}

/// Se o jogo abre só por este motor. É assim, a não ser que `FAVELA_SEM_CLASSICO=0` peça o contrário para um teste: nenhuma falha, escolha guardada ou
/// pedido de dentro do jogo leva ao motor que o Tequila traz junto.
pub(crate) fn so_este_motor() -> bool {
    std::env::var("FAVELA_SEM_CLASSICO").map_or(true, |v| v.trim() != "0")
}

/// O programa do jogo é compilado para processadores com tudo isto. Este aqui não é: ele confere antes, para nada cair sem explicação.
pub(super) fn processador() -> Result<()> {
    let falta = sem([
        ("AVX2", is_x86_feature_detected!("avx2")),
        ("FMA", is_x86_feature_detected!("fma")),
        ("BMI1", is_x86_feature_detected!("bmi1")),
        ("BMI2", is_x86_feature_detected!("bmi2")),
        ("F16C", is_x86_feature_detected!("f16c")),
        ("LZCNT", is_x86_feature_detected!("lzcnt")),
        ("MOVBE", is_x86_feature_detected!("movbe")),
    ]);
    if falta.is_empty() { Ok(()) } else { Err(Recusa::nova(Motivo::Processador, format!("the processor lacks {}", falta.join(", "))).into()) }
}

fn sem<const N: usize>(tem: [(&'static str, bool); N]) -> Vec<&'static str> {
    tem.into_iter().filter(|(_, tem)| !tem).map(|(nome, _)| nome).collect()
}

/// O motivo do que falta numa placa. `escrita`: por que ela não tem memória que o processador escreve no lugar, se não tem. Vale o primeiro nesta
/// ordem: não adianta mandar mexer na BIOS por uma placa que não serve.
pub(super) fn da_placa(falta: &[&str], escrita: Option<Motivo>) -> Motivo {
    let de = |nome: &&str| match *nome {
        "mesh" | "tiles" => Motivo::Placa,
        "escrita" => escrita.unwrap_or(Motivo::Driver),
        _ => Motivo::Driver,
    };
    let todos: Vec<_> = falta.iter().map(de).collect();
    [Motivo::Placa, Motivo::Windows, Motivo::Rebar].into_iter().find(|m| todos.contains(m)).unwrap_or(Motivo::Driver)
}

// ---- As pastas ---------------------------------------------------------------------------------------------------------------------------

/// A pasta do que é feito neste PC: `LARP_NATIVE_DIR`, ou `native` ao lado deste programa. O último nome tem de ser `native`, porque o jogo acha a pasta
/// dos mods por ele.
pub(super) fn pasta(beside: &Path) -> Result<PathBuf> {
    feita_em(beside, std::env::var_os("LARP_NATIVE_DIR").map(PathBuf::from).filter(|p| !p.as_os_str().is_empty()))
}

fn feita_em(beside: &Path, pedida: Option<PathBuf>) -> Result<PathBuf> {
    let Some(pedida) = pedida else { return Ok(beside.join("native")) };
    if !pedida.is_absolute() || pedida.file_name().is_none_or(|nome| !nome.eq_ignore_ascii_case("native")) {
        return Err(Recusa::nova(Motivo::Peca, format!("LARP_NATIVE_DIR has to be a full path that ends in \\native, and is {}", pedida.display())).into());
    }
    Ok(pedida)
}

/// O arquivo de ajustes: `LARP_SETTINGS_NAME`, só o nome, na pasta do de sempre. (`native/` faz a mesma conta em `settings/nome.rs`.)
pub(super) fn ajustes(de_sempre: PathBuf) -> PathBuf {
    com_nome(de_sempre, std::env::var("LARP_SETTINGS_NAME").ok().as_deref())
}

fn com_nome(de_sempre: PathBuf, pedido: Option<&str>) -> PathBuf {
    let nome = pedido.map_or("", str::trim);
    let serve = !nome.is_empty() && !nome.contains(['/', '\\', ':']) && !nome.trim_matches('.').is_empty() && !nome.chars().any(char::is_control);
    if serve { de_sempre.with_file_name(nome) } else { de_sempre }
}

// ---- A pausa do preparo ------------------------------------------------------------------------------------------------------------------

/// O lançador cria este arquivo para o preparo parar. (`preparing.stop` é de quem prepara atrás do jogo.)
const PARAR: &str = "preparar.parar";

pub(super) fn recomeca(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(PARAR));
}

pub(super) fn parou(folder: &Path) -> bool {
    folder.join(PARAR).is_file()
}

/// O erro de quem parou.
pub(super) fn parado() -> anyhow::Error {
    Recusa::nova(Motivo::Parado, "the preparation was stopped by the player").into()
}

/// Num processo que converte os arquivos do jogo: ele sai quando o arquivo aparece, e a próxima vez segue das peças que já estão no disco. A peça que
/// está sendo feita tem um tempo para terminar ([`entre_pecas`]).
pub(super) fn vigia(folder: &Path) {
    const TERMINA: std::time::Duration = std::time::Duration::from_secs(8);
    let folder = folder.to_owned();
    std::thread::spawn(move || {
        while !parou(&folder) {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        std::thread::sleep(TERMINA);
        std::process::exit(Motivo::Parado.codigo());
    });
}

/// Entre uma peça e outra: se é para parar, é agora.
pub(super) fn entre_pecas(folder: &Path) {
    if parou(folder) {
        std::process::exit(Motivo::Parado.codigo());
    }
}

/// Um processo nosso diz por esta linha com que código parou: o texto do erro vai na outra, como sempre.
const CODIGO: &str = "refused with: ";
static OUVIDO: AtomicU16 = AtomicU16::new(0);

/// A linha de um processo nosso para quem o começou.
pub(super) fn diz(erro: &anyhow::Error) {
    println!("{CODIGO}{}", motivo_de(erro, Motivo::ErroPreparo).codigo());
}

/// Se a linha é essa. O código fica para [`ouvido`].
pub(super) fn ouve(linha: &str) -> bool {
    let Some(codigo) = linha.strip_prefix(CODIGO).and_then(|n| n.trim().parse::<u16>().ok()) else { return false };
    OUVIDO.store(codigo, Relaxed);
    true
}

/// O motivo que o último processo nosso disse, ou `senao`.
pub(super) fn ouvido(senao: Motivo) -> Motivo {
    Motivo::de(OUVIDO.swap(0, Relaxed).into()).unwrap_or(senao)
}

// ---- O estado ----------------------------------------------------------------------------------------------------------------------------

/// Ao lado de `prepared.txt`: para que placa o último preparo terminou, e, quando ainda não havia lista de pipelines, o selo do que foi feito sem ela.
/// (`prepared.txt` guarda só um resumo de tudo junto, que não diz o que mudou.)
const FEITO: &str = "favela-preparo.txt";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Feito {
    pub(super) placa: String,
    pub(super) calculo: String,
}

impl Feito {
    pub(super) fn le(folder: &Path) -> Feito {
        let de = |chave: &str| super::kept(&folder.join(FEITO), chave).unwrap_or_default();
        Feito { placa: de("placa"), calculo: de("calculo") }
    }

    pub(super) fn grava(&self, folder: &Path) -> std::io::Result<()> {
        super::put(&folder.join(FEITO), format!("placa={}\ncalculo={}\n", uma_linha(&self.placa), self.calculo).as_bytes())
    }
}

/// O que o comando `estado` responde.
#[derive(Clone, Debug, Default)]
pub(super) struct Estado {
    pub(super) pronto: bool,
    /// Por que não está: `nunca`, `jogo`, `motor`, `placa`, `lista` ou `cache`.
    pub(super) motivo: &'static str,
    pub(super) placa: String,
    pub(super) driver: String,
    pub(super) recusa: Option<Recusa>,
    pub(super) espaco_preciso: u64,
    pub(super) espaco_livre: u64,
    /// Só foi feito o que não precisa da lista de pipelines, que nasce na primeira partida.
    pub(super) so_calculo: bool,
}

impl Estado {
    pub(super) fn json(&self) -> String {
        let recusa = self.recusa.as_ref().map_or_else(
            || "null".to_owned(),
            |r| format!("{{\"codigo\":{},\"chave\":{},\"detalhe\":{}}}", r.motivo.codigo(), texto(r.motivo.chave()), texto(&uma_linha(&r.detalhe))),
        );
        let falta = self.recusa.iter().flat_map(|r| &r.falta).map(|f| texto(f)).collect::<Vec<_>>().join(",");
        format!(
            "{{\"versao\":1,\"pronto\":{},\"motivo\":{},\"placa\":{},\"driver\":{},\"recusa\":{recusa},\"falta\":[{falta}],\"espaco_preciso\":{},\"espaco_livre\":{},\"so_calculo\":{}}}",
            self.pronto,
            texto(self.motivo),
            texto(&self.placa),
            texto(&self.driver),
            self.espaco_preciso,
            self.espaco_livre,
            self.so_calculo,
        )
    }
}

/// Um texto de JSON.
fn texto(t: &str) -> String {
    let mut fora = String::from("\"");
    for c in t.chars() {
        match c {
            '"' | '\\' => fora.extend(['\\', c]),
            c if u32::from(c) < 0x20 => fora.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => fora.push(c),
        }
    }
    fora + "\""
}

/// Se está tudo pronto para jogar. Só olha: nada é feito, nem criado.
pub(super) fn preparo(job: &super::prepare::Job, game: &Path, folder: &Path, source: &making::Source) -> Estado {
    use making::Why;
    let motivo = match making::why_missing(folder, source, &making::STEPS) {
        Some(Why::Missing) => Some("nunca"),
        Some(Why::OtherGame) => Some("jogo"),
        Some(Why::OtherCard) => Some("placa"),
        Some(Why::OtherMaker) => Some("motor"),
        None => None,
    };
    let (feito, so_calculo) = job.why_not();
    let lists = super::list::lists_in(&job.cache.join("pipelines"));
    let motivo = motivo
        .or_else(|| (feito != Some("nunca") && !(super::parts::are_ours(folder, super::parts::PARTS) && job.program.is_file())).then_some("motor"))
        .or(feito)
        .or_else(|| (game.is_file() && making::list_is_old(folder, &lists, super::parts::GIVEN.as_ref())).then_some("lista"));
    Estado { pronto: motivo.is_none(), motivo: motivo.unwrap_or(""), so_calculo: so_calculo && motivo.is_none(), ..Default::default() }
}

/// `estado <pasta do jogo>`: uma linha de JSON na saída, e código 0 sempre que deu para responder.
pub(crate) fn estado(paths: &[PathBuf]) -> i32 {
    match responde(paths) {
        Ok(estado) => {
            println!("{}", estado.json());
            0
        }
        Err(erro) => {
            println!("{}{erro:#}", super::window::FAILED);
            1
        }
    }
}

fn responde(paths: &[PathBuf]) -> Result<Estado> {
    let config = larp_core::Config::load()?;
    let beside = std::env::current_exe()?.parent().map(Path::to_owned).unwrap_or_default();
    let nao = |erro: anyhow::Error, motivo: Motivo| -> Result<Estado> {
        let erro = com(motivo)(erro);
        let recusa = erro.downcast::<Recusa>()?;
        Ok(Estado { motivo: "nunca", placa: recusa.placa.clone(), driver: recusa.driver.clone(), recusa: Some(recusa), ..Default::default() })
    };
    if let Err(erro) = processador() {
        return nao(erro, Motivo::Processador);
    }
    let folder = match pasta(&beside) {
        Ok(folder) => folder,
        Err(erro) => return nao(erro, Motivo::Peca),
    };
    let game = super::resolve_game_exe(paths, config.game_dir.as_deref())?;
    let title = game.parent().map(Path::to_owned).unwrap_or_default();
    let settings = ajustes(crate::translate::settings_path(&config, &[title]));
    let var = |nome: &str| std::env::var(nome).ok();
    let options = super::card::options(&super::settings_text(&settings), var("LARP_CVV").as_deref(), var("LARP_ADAPTER").as_deref());
    let selected = match super::preflight::ask(options) {
        Ok(selected) => selected,
        Err(erro) => return nao(erro, Motivo::Driver),
    };
    let (placa, driver) = nome_e_driver(&selected.description);
    let build = match super::known(&game) {
        Ok(build) => build,
        Err(erro) => return Ok(Estado { motivo: "jogo", placa, driver, ..nao(erro, Motivo::Jogo)? }),
    };
    let kind = super::preflight::kind(&selected.description).to_owned();
    let (made_for, by) = (format!("{build} {kind}"), super::made_by(&kind));
    let source = making::Source { build: &made_for, by: &by };
    let job = super::prepare::Job { program: folder.join(super::PROGRAM), threads: 1, log: None, card: selected.description, cache: config.cache_dir };
    let pronto = preparo(&job, &game, &folder, &source);
    let programas = if job.program.is_file() { 0 } else { super::PROGRAMS };
    let preciso = programas + making::needs(&folder, &source, &making::STEPS) + super::prepare::ROOM + super::spare(var("LARP_KEEP_MIN_FREE_MB").as_deref());
    Ok(Estado { placa, driver, espaco_preciso: if pronto.pronto { 0 } else { preciso }, espaco_livre: super::free(que_existe(&folder)).unwrap_or(0), ..pronto })
}

/// O nome e o driver em `NOME, driver 32.0.1.2, programs for ...` ([`super::preflight`]).
pub(super) fn nome_e_driver(card: &str) -> (String, String) {
    let (nome, resto) = card.split_once(", driver ").unwrap_or((card, ""));
    (nome.to_owned(), resto.split(',').next().unwrap_or_default().trim().to_owned())
}

/// A pasta que há mais perto desta, para perguntar pelo disco dela sem criar nada.
pub(super) fn que_existe(folder: &Path) -> &Path {
    folder.ancestors().find(|p| p.is_dir()).unwrap_or(folder)
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;

    #[test]
    fn cada_motivo_tem_o_seu_codigo_e_a_sua_chave() {
        assert_eq!(Motivo::TODOS.map(Motivo::codigo).to_vec(), (80..=92).collect::<Vec<_>>());
        let chaves: std::collections::BTreeSet<_> = Motivo::TODOS.map(Motivo::chave).into_iter().collect();
        assert_eq!(chaves.len(), 13);
        assert_eq!((Motivo::de(81), Motivo::de(1), Motivo::de(0)), (Some(Motivo::Rebar), None, None));
        let r = Recusa::nova(Motivo::Rebar, "one\r\n two\tthree\n");
        assert_eq!(r.linha(), "RECUSA 81 rebar\tone two three");
    }

    #[test]
    fn o_erro_guarda_o_primeiro_motivo_e_disco_cheio_e_espaco() {
        let de = |e: &anyhow::Error| e.downcast_ref::<Recusa>().unwrap().motivo;
        let erro = com(Motivo::Peca)(anyhow::anyhow!("x").context("y"));
        assert_eq!((de(&erro), erro.to_string()), (Motivo::Peca, "y: x".to_owned()));
        assert_eq!(de(&com(Motivo::Inicio)(erro)), Motivo::Peca);
        let cheio = anyhow::Error::from(std::io::Error::from(std::io::ErrorKind::StorageFull)).context("writing");
        assert_eq!(de(&com(Motivo::Peca)(cheio)), Motivo::Espaco);
    }

    /// Fichas de placas, cada uma com o que se sabe da geração dela.
    #[test]
    fn a_placa_que_nao_serve_vai_antes_da_bios() {
        use Motivo::*;
        for (qual, falta, escrita, motivo) in [
            ("GTX 1080", &["mesh", "escrita"][..], Some(Rebar), Placa),
            ("RTX 2070", &["escrita"], Some(Rebar), Rebar),
            ("RTX 3070 num Windows 10", &["escrita"], Some(Windows), Windows),
            ("RTX 3070 com driver velho", &["escrita"], Some(Driver), Driver),
            ("RX 5700", &["mesh", "tiles", "escrita"], Some(Rebar), Placa),
            ("RX 6800 com driver velho", &["barreiras"], None, Driver),
            ("RX 7900 com driver velho e sem ReBAR", &["barreiras", "modelo", "escrita"], Some(Rebar), Rebar),
            ("Iris Xe", &["mesh", "binding", "escrita"], Some(Windows), Placa),
            ("Arc A770", &["binding"], None, Driver),
        ] {
            assert_eq!(da_placa(falta, escrita), motivo, "{qual}");
        }
    }

    #[test]
    fn o_processador_que_nao_serve_diz_o_que_falta() {
        assert_eq!(sem([("AVX2", true), ("FMA", false), ("BMI2", false)]), ["FMA", "BMI2"]);
        assert!(processador().is_ok(), "este PC compila e testa o motor");
    }

    #[test]
    fn a_pasta_e_o_arquivo_de_ajustes_sao_os_pedidos() {
        let beside = Path::new(r"C:\jogo");
        assert_eq!(feita_em(beside, None).unwrap(), beside.join("native"));
        assert_eq!(feita_em(beside, Some(r"D:\cache\motor-nativo\native".into())).unwrap(), Path::new(r"D:\cache\motor-nativo\native"));
        for errada in [r"native", r"cache\native", r"D:\cache\outra"] {
            assert!(feita_em(beside, Some(errada.into())).is_err(), "{errada}");
        }
        let sempre = Path::new(r"C:\dados\7952987A\settings.ini");
        assert_eq!(com_nome(sempre.into(), Some(" settings-nativo.ini ")), Path::new(r"C:\dados\7952987A\settings-nativo.ini"));
        for pedido in [None, Some(""), Some(r"..\x.ini"), Some("a/b.ini"), Some("..")] {
            assert_eq!(com_nome(sempre.into(), pedido), sempre);
        }
    }

    #[test]
    fn a_pausa_e_um_arquivo_e_recomecar_apaga() {
        let at = Scratch::new("parar");
        assert!(!parou(&at.0));
        std::fs::write(at.0.join(PARAR), b"").unwrap();
        assert!(parou(&at.0));
        recomeca(&at.0);
        assert!(!parou(&at.0));
    }

    #[test]
    fn o_codigo_de_um_processo_nosso_chega_a_quem_o_comecou() {
        assert!(!ouve("PROGRESS 1/2") && !ouve("refused with: x"));
        assert!(ouve("refused with: 86"));
        assert_eq!((ouvido(Motivo::ErroPreparo), ouvido(Motivo::ErroPreparo)), (Motivo::Espaco, Motivo::ErroPreparo));
    }

    #[test]
    fn a_recusa_da_placa_atravessa_de_um_processo_para_o_outro() {
        let r = Recusa { falta: vec!["mesh".into(), "escrita".into()], placa: "Card 1".into(), driver: "32.0.1.2".into(), ..Recusa::nova(Motivo::Placa, "x") };
        let veio = Recusa::ouvida(&format!("D3D12 runtime: x\n{}\r\nno card: x\n", r.dita())).unwrap();
        assert_eq!((veio.motivo, veio.falta, veio.placa, veio.driver), (Motivo::Placa, r.falta, r.placa, r.driver));
        assert!(Recusa::ouvida("no card: x\n").is_none());
    }

    /// O caminho todo do preparo, com arquivos de mentira: por que não está pronto, e quando está.
    #[test]
    fn o_preparo_diz_por_que_nao_esta_pronto() {
        let at = Scratch::new("preparo");
        let (folder, cache, game) = (at.0.join("native"), at.0.join("cache"), at.0.join("game.exe"));
        std::fs::create_dir_all(cache.join("pipelines/pc")).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&game, b"x").unwrap();
        let job = super::super::prepare::Job { program: folder.join(super::super::PROGRAM), threads: 1, log: None, card: "Card, driver 1".into(), cache };
        let source = making::Source { build: "abc nvidia-32", by: "" };
        let antes: Vec<_> = std::fs::read_dir(&folder).unwrap().collect();
        let e = preparo(&job, &game, &folder, &source);
        assert_eq!((e.pronto, e.motivo, e.so_calculo), (false, "nunca", false));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), antes.len(), "só olha");
    }

    /// Nada que sai daqui fala do outro motor, nem do nome do projeto de onde este veio.
    #[test]
    fn as_janelas_do_preparo_nao_falam_de_outra_versao() {
        for look in [&super::super::PREPARE_MAKING, &super::super::PREPARE_PIPELINES] {
            let texto = format!("{} {} {} {}", look.title, look.about, look.play, look.play_about).to_lowercase();
            for fora in ["classic", "native", "tequila"] {
                assert!(!texto.contains(fora), "{texto}");
            }
        }
    }

    #[test]
    fn o_estado_e_uma_linha_de_json() {
        let nunca = Estado { motivo: "nunca", placa: "Placa \"A\"".into(), driver: "32.0.1.2".into(), ..Default::default() };
        assert_eq!(
            nunca.json(),
            r#"{"versao":1,"pronto":false,"motivo":"nunca","placa":"Placa \"A\"","driver":"32.0.1.2","recusa":null,"falta":[],"espaco_preciso":0,"espaco_livre":0,"so_calculo":false}"#
        );
        let recusa = Recusa { falta: vec!["mesh".into(), "escrita".into()], ..Recusa::nova(Motivo::Placa, "lacks\nmesh shaders") };
        let json = Estado { recusa: Some(recusa), ..Default::default() }.json();
        assert!(json.contains(r#""recusa":{"codigo":80,"chave":"placa","detalhe":"lacks mesh shaders"},"falta":["mesh","escrita"]"#), "{json}");
        assert!(!json.contains('\n'));
        assert_eq!(nome_e_driver("Card, one, driver 32.0.15.1, programs for nvidia-32"), ("Card, one".into(), "32.0.15.1".into()));
        assert_eq!(nome_e_driver("Card"), ("Card".into(), String::new()));
    }

    #[test]
    fn o_que_foi_feito_e_lembrado() {
        let at = Scratch::new("feito");
        assert_eq!(Feito::le(&at.0), Feito::default());
        let feito = Feito { placa: "Card, driver 1".into(), calculo: "abc".into() };
        feito.grava(&at.0).unwrap();
        assert_eq!(Feito::le(&at.0), feito);
    }
}
