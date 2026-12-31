//! FAVELA (ported from our earlier engine, `larp-hle`'s `online.rs`, GPL-3.0-or-later): the "Online" panel, in a multiplayer or co-op session the
//! launcher started (`FAVELA_ONLINE=multiplayer|coop`; with nothing set the
//! tab is not there). It shows every function of the session and its key:
//! sixm's own keys, the server and its players, and the commands the
//! server's resources registered, each with what it does. Where it can, a
//! line also does the function: it sends the command to sixm through larp's
//! control file (`LARP_CONTROL`, `<id> mod sixm <command>`), which sixm's
//! host already follows; the others show the key and the explanation only.
//!
//! What it reads is sixm's own note (`FAVELA_ONLINE_ESTADO`, the launcher
//! names sixm's `favela-online.txt`): one fact a line, its fields separated
//! by tabs (`favela-online 1`, `modo`, `estado`, `servidor`, `eu`, `jogador`,
//! `tecla`, `recurso`, `comando`). It is read at most once a second. Nothing
//! here touches the title or the network: the game's own network stays off.

mod textos;

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How a word is coloured: as it is now (green), quiet, or in its own colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Now,
    Dim,
    Rgb([u8; 3]),
}

/// The words of `key`, if there are any: [`textos`], else the program's own.
fn sabe(key: &str) -> Option<&'static str> {
    let ours = || {
        let &(_, en, pt) = textos::TEXTOS.get(textos::TEXTOS.binary_search_by_key(&key, |t| t.0).ok()?)?;
        Some(if larp_core::i18n::language().starts_with("pt") { pt } else { en })
    };
    // (The program has `online.*` keys of its own, for another co-op than sixm's.)
    ours().or_else(|| larp_core::i18n::lookup(key))
}

/// The words of `key` in the player's language.
pub fn texto(key: &str) -> String {
    sabe(key).unwrap_or(key).to_owned()
}

/// ... with `{0}`, `{1}` filled in.
pub fn com(key: &str, args: &[&str]) -> String {
    args.iter().enumerate().fold(texto(key), |text, (i, arg)| text.replace(&format!("{{{i}}}"), arg))
}

/// Whether keys, mouse and pads are kept from the game now: a panel of ours has them, or the session's own chat or menu.
pub(crate) fn tira_a_entrada_do_jogo() -> bool {
    crate::panels::open() || crate::mods::entrada_presa() || crate::funcoes::bench::product::locked()
}

/// At the start, once the player's settings are read: whether the ping is shown over the picture (`online_ping`, as the launcher writes it).
pub fn comeca() {
    if !ativo() {
        return;
    }
    let ligado = crate::settings::do_painel(PING_CHAVE).is_some_and(|v| v.eq_ignore_ascii_case("on"));
    PING_NA_TELA.store(ligado, std::sync::atomic::Ordering::Relaxed);
    crate::panels::online_f10::registra();
    anunciar();
}

/// The player turned the ping over the picture on or off: at once, and in the settings file.
pub fn muda_ping_na_tela() {
    let agora = !PING_NA_TELA.fetch_xor(true, std::sync::atomic::Ordering::Relaxed);
    if let Err(why) = crate::settings::guarda_do_painel(PING_CHAVE, if agora { "on" } else { "off" }) {
        tracing::warn!("online: {PING_CHAVE}: {why}");
    }
}

/// The setting for the ping beside the figures, in the section the launcher has it in.
pub const PING_CHAVE: &str = "online_ping";

/// The session's mode as the launcher says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modo {
    Multiplayer,
    Coop,
}

/// `FAVELA_ONLINE`: `multiplayer` or `coop` (anything else: no session, no tab).
pub fn modo() -> Option<Modo> {
    modo_de(std::env::var("FAVELA_ONLINE").ok().as_deref())
}

pub fn modo_de(v: Option<&str>) -> Option<Modo> {
    match v.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("multiplayer") => Some(Modo::Multiplayer),
        Some("coop") | Some("co-op") => Some(Modo::Coop),
        _ => None,
    }
}

/// Whether the tab is shown.
pub fn ativo() -> bool {
    modo().is_some()
}

/// What sixm's note says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Estado {
    /// The note was there and had the right first line.
    pub lido: bool,
    pub historia: bool,
    pub estado: String,
    pub servidor: Option<String>,
    pub eu: Option<(u32, String)>,
    pub jogadores: Vec<(u32, String)>,
    /// (action, key, what it does).
    pub teclas: Vec<(String, String, String)>,
    pub recursos: Vec<String>,
    /// (resource, name, restricted, help).
    pub comandos: Vec<(String, String, bool, String)>,
    /// The line to the server, from sixm's own datagram echo (once a second; the last ~2 minutes): now, min, mean, max, jitter (ms).
    pub ping: Option<(f64, f64, f64, f64, f64)>,
    /// QUIC's packets sent and lost on the connection, and the share lost (%).
    pub pacotes: Option<(u64, u64, f64)>,
    /// QUIC's own round-trip estimate (ms).
    pub quic_rtt: Option<f64>,
    /// The server's address and port as joined, and this PC's address on the way out.
    pub remoto: Option<(String, u16)>,
    pub local: Option<String>,
    /// How it was reached: "local" (the home network), "led" (through the introducer's hole punch, direct), "direct".
    pub via: Option<String>,
    /// sixm's build and protocol.
    pub versao: Option<(u32, u32)>,
}

/// The note's text as [`Estado`]. A line that is not understood is passed over.
pub fn ler(texto: &str) -> Estado {
    let mut e = Estado::default();
    for (i, linha) in texto.lines().enumerate() {
        let f: Vec<&str> = linha.split('\t').collect();
        if i == 0 {
            if f.first() != Some(&"favela-online") {
                return Estado::default();
            }
            e.lido = true;
            continue;
        }
        match f.as_slice() {
            ["modo", m] => e.historia = *m == "story",
            ["estado", s] => e.estado = (*s).to_owned(),
            ["servidor", s] => e.servidor = Some((*s).to_owned()),
            ["eu", id, nome] => e.eu = id.parse().ok().map(|id| (id, (*nome).to_owned())),
            ["jogador", id, nome] => {
                if let Ok(id) = id.parse() {
                    e.jogadores.push((id, (*nome).to_owned()));
                }
            }
            ["tecla", acao, tecla, que] => e.teclas.push(((*acao).to_owned(), (*tecla).to_owned(), (*que).to_owned())),
            ["recurso", r] => e.recursos.push((*r).to_owned()),
            ["comando", r, nome, restrito, ajuda] => e.comandos.push(((*r).to_owned(), (*nome).to_owned(), *restrito == "1", (*ajuda).to_owned())),
            ["ping", a, b, c, d, j] => {
                if let (Ok(a), Ok(b), Ok(c), Ok(d), Ok(j)) = (a.parse(), b.parse(), c.parse(), d.parse(), j.parse()) {
                    e.ping = Some((a, b, c, d, j));
                }
            }
            ["pacotes", s, l, p] => {
                if let (Ok(s), Ok(l), Ok(p)) = (s.parse(), l.parse(), p.parse()) {
                    e.pacotes = Some((s, l, p));
                }
            }
            ["quic_rtt", r] => e.quic_rtt = r.parse().ok(),
            ["remoto", ip, porta] => e.remoto = porta.parse().ok().map(|p| ((*ip).to_owned(), p)),
            ["local", ip] => e.local = Some((*ip).to_owned()),
            ["via", v] => e.via = Some((*v).to_owned()),
            ["versao", b, p] => e.versao = b.parse().ok().zip(p.parse().ok()),
            _ => {}
        }
    }
    e
}

fn arquivo() -> Option<PathBuf> {
    std::env::var_os("FAVELA_ONLINE_ESTADO").map(PathBuf::from)
}

static CACHE: Mutex<Option<(Instant, Estado)>> = Mutex::new(None);

/// sixm's note now (read again at most once a second).
pub fn estado() -> Estado {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, e)) = c.as_ref()
        && at.elapsed() < Duration::from_secs(1)
    {
        return e.clone();
    }
    let e = arquivo().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| ler(&t)).unwrap_or_default();
    *c = Some((Instant::now(), e.clone()));
    e
}

/// One line of the tab: a header, a fact, or a function (`acao`: the command sent to sixm).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linha {
    pub titulo: String,
    pub valor: String,
    pub sobre: String,
    pub acao: Option<String>,
    pub cabecalho: bool,
}

fn fato(titulo: String, valor: String, sobre: String) -> Linha {
    Linha { titulo, valor, sobre, acao: None, cabecalho: false }
}

fn cabecalho(titulo: String) -> Linha {
    Linha { titulo, valor: String::new(), sobre: String::new(), acao: None, cabecalho: true }
}

/// The command a key of sixm does, when it has one (the others open things only the key opens).
fn acao_da_tecla(acao: &str) -> Option<&'static str> {
    match acao {
        "menu" => Some("menu"),
        "console" => Some("console open"),
        "ride" => Some("ride"),
        _ => None,
    }
}

/// The tab's lines for `e`, in mode `modo`. `t` gives a text of the locales (`t(key)`), `f` a text with its `{}` filled.
pub fn linhas(modo: Modo, e: &Estado, t: &dyn Fn(&str) -> String, f: &dyn Fn(&str, &[&str]) -> String) -> Vec<Linha> {
    let mut v = vec![cabecalho(t("online.sessao"))];
    let nome_modo = t(if modo == Modo::Coop { "online.modo.coop" } else { "online.modo.multi" });
    v.push(fato(t("online.modo"), nome_modo, t(if modo == Modo::Coop { "online.modo.coop.about" } else { "online.modo.multi.about" })));
    if !e.lido {
        v.push(fato(t("online.sem_estado"), String::new(), t("online.sem_estado.about")));
        return v;
    }
    v.push(fato(t("online.servidor"), e.servidor.clone().unwrap_or_else(|| "-".to_owned()), e.estado.clone()));
    if let Some((id, nome)) = &e.eu {
        v.push(fato(t("online.voce"), format!("#{id} {nome}"), t("online.voce.about")));
    }
    v.push(cabecalho(f("online.jogadores", &[&e.jogadores.len().to_string()])));
    if e.jogadores.is_empty() {
        v.push(fato(t("online.ninguem"), String::new(), t("online.ninguem.about")));
    }
    for (id, nome) in &e.jogadores {
        v.push(Linha { titulo: nome.clone(), valor: t("online.ir_ate"), sobre: t("online.ir_ate.about"), acao: Some(format!("tp #{id}")), cabecalho: false });
    }
    v.push(cabecalho(t("online.teclas")));
    for (acao, tecla, que) in &e.teclas {
        let titulo = sabe(&format!("online.tecla.{acao}")).map(str::to_owned).unwrap_or_else(|| que.clone());
        let sobre = match acao_da_tecla(acao) {
            Some(_) => f("online.tecla.faz", &[tecla]),
            None => f("online.tecla.so", &[tecla]),
        };
        v.push(Linha { titulo, valor: tecla.clone(), sobre, acao: acao_da_tecla(acao).map(str::to_owned), cabecalho: false });
    }
    v.push(cabecalho(f("online.comandos", &[&e.recursos.join(", ")])));
    if e.comandos.is_empty() {
        v.push(fato(t("online.sem_comandos"), String::new(), t("online.sem_comandos.about")));
    }
    for (recurso, nome, restrito, ajuda) in &e.comandos {
        let sobre = if ajuda.is_empty() { f("online.comando.sem_ajuda", &[recurso]) } else { format!("{ajuda} ({recurso})") };
        if *restrito {
            v.push(fato(format!("/{nome}"), t("online.so_admin"), sobre));
        } else {
            v.push(Linha { titulo: format!("/{nome}"), valor: t("online.executar"), sobre, acao: Some(format!("execute /{nome}")), cabecalho: false });
        }
    }
    v.push(cabecalho(t("online.acoes")));
    v.push(Linha { titulo: t("online.sair"), valor: t("online.executar"), sobre: t("online.sair.about"), acao: Some("disconnect".to_owned()), cabecalho: false });
    v
}

// ---- the line to the server: the F10 footer, the "Rede" tab and the ping beside the fps counter --------------------------------

/// The server's name and region as the launcher knows them (the list or the invite): `FAVELA_ONLINE_SERVIDOR`, `FAVELA_ONLINE_REGIAO`.
pub fn servidor_nome() -> Option<String> {
    std::env::var("FAVELA_ONLINE_SERVIDOR").ok().filter(|s| !s.trim().is_empty())
}

pub fn regiao() -> Option<String> {
    std::env::var("FAVELA_ONLINE_REGIAO").ok().filter(|s| !s.trim().is_empty())
}

/// The region of an address with no outside service: this PC, the home network, or not known (`None`).
pub fn regiao_do_endereco(ip: &str) -> Option<&'static str> {
    let ip: std::net::IpAddr = ip.parse().ok()?;
    match ip {
        std::net::IpAddr::V4(v) if v.is_loopback() => Some("online.regiao.este_pc"),
        std::net::IpAddr::V4(v) if v.is_private() || v.is_link_local() => Some("online.regiao.casa"),
        std::net::IpAddr::V6(v) if v.is_loopback() => Some("online.regiao.este_pc"),
        _ => None,
    }
}

/// A ping's colour: green under 80 ms, yellow under 150, red from there.
pub fn tom_do_ping(ms: f64) -> Tone {
    if ms < 80.0 {
        Tone::Now
    } else if ms < 150.0 {
        Tone::Rgb([236, 206, 76])
    } else {
        Tone::Rgb([236, 96, 96])
    }
}

/// The region said in words: the launcher's, else by the address (this PC / home), else nothing.
fn regiao_texto(e: &Estado, t: &dyn Fn(&str) -> String) -> Option<String> {
    regiao().or_else(|| e.remoto.as_ref().and_then(|(ip, _)| regiao_do_endereco(ip)).map(t))
}

/// The F10 footer in an online session: "Ping 34 ms · <server> (<region>)", coloured by the ping; "measuring" until the first echo.
pub fn rodape(e: &Estado, t: &dyn Fn(&str) -> String, f: &dyn Fn(&str, &[&str]) -> String) -> (String, Tone) {
    let nome = servidor_nome().or_else(|| e.servidor.clone()).unwrap_or_default();
    let onde = regiao_texto(e, t).map(|r| format!(" ({r})")).unwrap_or_default();
    match e.ping {
        Some((agora, ..)) => (f("online.rodape", &[&format!("{agora:.0}"), &format!("{nome}{onde}")]), tom_do_ping(agora)),
        None => (f("online.rodape.medindo", &[&format!("{nome}{onde}")]), Tone::Dim),
    }
}

/// Show the ping beside the fps counter (the "Rede" tab's switch; the settings file keeps it: `online_ping`).
pub static PING_NA_TELA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Show this PC's public address in the "Rede" tab (only when asked, and only what the launcher found on the home router).
pub static MOSTRAR_IP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// What the fps counter shows under itself (`larp_gpu::overlay::perf::set_ping_source`): the ping, coloured, in an online session with
/// the switch on.
pub fn ping_na_tela() -> Option<(String, Tone)> {
    if modo().is_none() || !PING_NA_TELA.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let e = estado();
    Some(match e.ping {
        Some((agora, ..)) => (format!("ping {agora:.0} ms"), tom_do_ping(agora)),
        None => ("ping -".to_owned(), Tone::Dim),
    })
}

/// The "Rede" tab's actions (not commands to sixm): the on-screen ping and showing the public address.
pub const ACAO_PING_NA_TELA: &str = "#ping-na-tela";
pub const ACAO_MOSTRAR_IP: &str = "#mostrar-ip";

/// The "Rede" tab: the server (name, address, port, region), the ping now / min / mean / max, the packets lost, the jitter, the
/// players, sixm's build and protocol, how it was reached, this PC's address on the way out (the public one only when asked).
pub fn linhas_rede(e: &Estado, t: &dyn Fn(&str) -> String, f: &dyn Fn(&str, &[&str]) -> String) -> Vec<Linha> {
    let ms = |v: f64| format!("{v:.0} ms");
    let mut v = vec![cabecalho(t("online.rede.servidor"))];
    if !e.lido {
        v.push(fato(t("online.sem_estado"), String::new(), t("online.sem_estado.about")));
        return v;
    }
    v.push(fato(t("online.rede.nome"), servidor_nome().unwrap_or_else(|| "-".to_owned()), t("online.rede.nome.about")));
    match &e.remoto {
        Some((ip, porta)) => {
            v.push(fato(t("online.rede.endereco"), ip.clone(), String::new()));
            v.push(fato(t("online.rede.porta"), porta.to_string(), String::new()));
        }
        None => v.push(fato(t("online.rede.endereco"), e.servidor.clone().unwrap_or_else(|| "-".to_owned()), String::new())),
    }
    v.push(fato(t("online.rede.regiao"), regiao_texto(e, t).unwrap_or_else(|| t("online.regiao.nao_informada")), t("online.rede.regiao.about")));
    v.push(fato(t("online.rede.jogadores"), (e.jogadores.len() + usize::from(e.eu.is_some())).to_string(), String::new()));
    v.push(cabecalho(t("online.rede.linha")));
    match e.ping {
        Some((agora, min, media, max, jitter)) => {
            v.push(fato(t("online.rede.ping"), ms(agora), t("online.rede.ping.about")));
            v.push(fato(t("online.rede.ping_min_med_max"), format!("{} / {} / {}", ms(min), ms(media), ms(max)), t("online.rede.ping_janela")));
            v.push(fato(t("online.rede.jitter"), format!("{jitter:.1} ms"), t("online.rede.jitter.about")));
        }
        None => v.push(fato(t("online.rede.ping"), t("online.rede.medindo"), String::new())),
    }
    if let Some((enviados, perdidos, perda)) = e.pacotes {
        v.push(fato(t("online.rede.perda"), format!("{perda:.1} %"), f("online.rede.perda.about", &[&perdidos.to_string(), &enviados.to_string()])));
    }
    if let Some(r) = e.quic_rtt {
        v.push(fato(t("online.rede.quic_rtt"), ms(r), t("online.rede.quic_rtt.about")));
    }
    v.push(fato(t("online.rede.conexao"), t(match e.via.as_deref() { Some("local") => "online.rede.via.local", Some("led") => "online.rede.via.led", _ => "online.rede.via.direta" }),
        t("online.rede.conexao.about")));
    v.push(cabecalho(t("online.rede.voce")));
    v.push(fato(t("online.rede.ip_local"), e.local.clone().unwrap_or_else(|| "-".to_owned()), String::new()));
    let mostrar = MOSTRAR_IP.load(std::sync::atomic::Ordering::Relaxed);
    let publico = if !mostrar { t("online.rede.ip_oculto") } else { std::env::var("FAVELA_ONLINE_IP_PUBLICO").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| t("online.rede.ip_sem")) };
    v.push(Linha { titulo: t("online.rede.ip_publico"), valor: publico, sobre: t("online.rede.ip_publico.about"), acao: Some(ACAO_MOSTRAR_IP.to_owned()), cabecalho: false });
    if let Some((build, proto)) = e.versao {
        v.push(fato(t("online.rede.versao"), format!("sixm build {build} · p{proto}"), String::new()));
    }
    v.push(cabecalho(t("online.rede.tela")));
    let ligado = PING_NA_TELA.load(std::sync::atomic::Ordering::Relaxed);
    v.push(Linha { titulo: t("online.rede.ping_na_tela"), valor: t(if ligado { "menu.choice.on" } else { "menu.choice.off" }), sobre: t("online.rede.ping_na_tela.about"),
        acao: Some(ACAO_PING_NA_TELA.to_owned()), cabecalho: false });
    v
}

/// Only these go to sixm from the menu: its fixed commands, `tp #<id>` and `execute /<one word>`.
pub fn comando_permitido(cmd: &str) -> bool {
    match cmd {
        "menu" | "console open" | "ride" | "disconnect" => true,
        _ => {
            if let Some(id) = cmd.strip_prefix("tp #") {
                return !id.is_empty() && id.chars().all(|c| c.is_ascii_digit());
            }
            if let Some(nome) = cmd.strip_prefix("execute /") {
                return !nome.is_empty() && nome.len() <= 64 && nome.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            }
            false
        }
    }
}

/// Sends `cmd` to sixm: one line `f10 mod sixm <cmd>` at the end of larp's control file. Err with why not.
pub fn enviar(cmd: &str) -> Result<(), String> {
    use std::io::Write;
    if !comando_permitido(cmd) {
        return Err(com("online.note.not_allowed", &[cmd]));
    }
    let Some(path) = std::env::var_os("LARP_CONTROL") else {
        return Err(texto("online.note.no_channel"));
    };
    let mut file = std::fs::OpenOptions::new().append(true).create(true).open(&path).map_err(|e| e.to_string())?;
    writeln!(file, "f10 mod sixm {cmd}").map_err(|e| e.to_string())?;
    tracing::info!(target: "tequila_pc::online", command = cmd, "online: the F10 menu sent a command to sixm");
    Ok(())
}

/// Once a run, the proof that the tab is there (the launcher's online session).
pub fn anunciar() {
    static DITO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if let Some(m) = modo()
        && !DITO.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        tracing::info!(target: "tequila_pc::online", mode = ?m, state_file = ?arquivo(), control = ?std::env::var_os("LARP_CONTROL"), "online: a session of the launcher's; the panel is on F6");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTA: &str = "favela-online\t1\nmodo\tstory\nestado\tjoined\nservidor\t127.0.0.1:30120\neu\t2\tFavelaA\njogador\t3\tFavelaB\n\
tecla\tmenu\tF8\tServer browser\ntecla\troster\t`\tPlayer list\nrecurso\tchat\ncomando\tchat\ttp\t0\tTeleport to a player\n\
comando\tchat\tsay\t1\tSay as the server\nrecurso\tplayerblips\ncomando\tplayerblips\tblips\t0\t\nlixo\n";

    fn t(k: &str) -> String {
        k.to_owned()
    }
    fn f(k: &str, a: &[&str]) -> String {
        format!("{k}:{}", a.join(","))
    }

    #[test]
    fn the_mode_comes_from_the_launcher_only() {
        assert_eq!(modo_de(Some("multiplayer")), Some(Modo::Multiplayer));
        assert_eq!(modo_de(Some(" CoOp ")), Some(Modo::Coop));
        assert_eq!(modo_de(Some("single")), None);
        assert_eq!(modo_de(None), None);
    }

    #[test]
    fn the_note_is_read_and_odd_lines_passed_over() {
        let e = ler(NOTA);
        assert!(e.lido && e.historia);
        assert_eq!(e.servidor.as_deref(), Some("127.0.0.1:30120"));
        assert_eq!(e.eu, Some((2, "FavelaA".to_owned())));
        assert_eq!(e.jogadores, vec![(3, "FavelaB".to_owned())]);
        assert_eq!(e.teclas.len(), 2);
        assert_eq!(e.recursos, vec!["chat".to_owned(), "playerblips".to_owned()]);
        assert_eq!(e.comandos.len(), 3);
        assert!(e.comandos[1].2);
        assert!(!ler("outra coisa\nmodo\tstory").lido);
    }

    #[test]
    fn every_function_has_its_line_and_only_safe_ones_act() {
        let e = ler(NOTA);
        let v = linhas(Modo::Coop, &e, &t, &f);
        let acoes: Vec<&str> = v.iter().filter_map(|l| l.acao.as_deref()).collect();
        assert_eq!(acoes, vec!["tp #3", "menu", "execute /tp", "execute /blips", "disconnect"]);
        // The roster key and the admins' command are there, shown only.
        assert!(v.iter().any(|l| l.valor == "`" && l.acao.is_none()));
        assert!(v.iter().any(|l| l.titulo == "/say" && l.acao.is_none() && l.valor == "online.so_admin"));
        assert!(acoes.iter().all(|a| comando_permitido(a)));
        // No note yet: the mode and the reason, nothing to do.
        let vazio = linhas(Modo::Multiplayer, &Estado::default(), &t, &f);
        assert!(vazio.iter().all(|l| l.acao.is_none()) && vazio.iter().any(|l| l.titulo == "online.sem_estado"));
    }

    const NOTA_REDE: &str = "favela-online\t1\nversao\t185\t11\nping\t34\t28\t31\t60\t4.5\npacotes\t1200\t6\t0.50\nquic_rtt\t33\n\
remoto\t192.168.0.10\t30120\nlocal\t192.168.0.22\nvia\tlocal\neu\t2\tA\njogador\t3\tB\n";

    #[test]
    fn the_line_figures_are_read() {
        let e = ler(NOTA_REDE);
        assert_eq!(e.ping, Some((34.0, 28.0, 31.0, 60.0, 4.5)));
        assert_eq!(e.pacotes, Some((1200, 6, 0.5)));
        assert_eq!(e.quic_rtt, Some(33.0));
        assert_eq!(e.remoto, Some(("192.168.0.10".to_owned(), 30120)));
        assert_eq!(e.local.as_deref(), Some("192.168.0.22"));
        assert_eq!(e.via.as_deref(), Some("local"));
        assert_eq!(e.versao, Some((185, 11)));
    }

    #[test]
    fn the_ping_is_green_yellow_red_and_the_region_needs_no_service() {
            assert_eq!(tom_do_ping(34.0), Tone::Now);
        assert_eq!(tom_do_ping(120.0), Tone::Rgb([236, 206, 76]));
        assert_eq!(tom_do_ping(200.0), Tone::Rgb([236, 96, 96]));
        assert_eq!(regiao_do_endereco("127.0.0.1"), Some("online.regiao.este_pc"));
        assert_eq!(regiao_do_endereco("192.168.0.10"), Some("online.regiao.casa"));
        assert_eq!(regiao_do_endereco("203.0.113.5"), None);
        let (texto, tom) = rodape(&ler(NOTA_REDE), &t, &f);
        assert!(texto.starts_with("online.rodape:34,") && texto.contains("online.regiao.casa") && tom == Tone::Now);
        assert_eq!(rodape(&Estado { lido: true, ..Estado::default() }, &t, &f).1, Tone::Dim);
    }

    #[test]
    fn the_rede_tab_has_every_figure_and_hides_the_public_address() {
        let v = linhas_rede(&ler(NOTA_REDE), &t, &f);
        let tem = |titulo: &str| v.iter().any(|l| l.titulo == titulo);
        for titulo in ["online.rede.nome", "online.rede.endereco", "online.rede.porta", "online.rede.regiao", "online.rede.jogadores", "online.rede.ping",
            "online.rede.ping_min_med_max", "online.rede.jitter", "online.rede.perda", "online.rede.conexao", "online.rede.ip_local", "online.rede.ip_publico", "online.rede.versao"] {
            assert!(tem(titulo), "{titulo}");
        }
        assert!(v.iter().any(|l| l.titulo == "online.rede.ip_publico" && l.valor == "online.rede.ip_oculto"));
        assert!(v.iter().any(|l| l.valor == "28 ms / 31 ms / 60 ms"));
        assert!(v.iter().any(|l| l.titulo == "online.rede.jogadores" && l.valor == "2"));
        assert!(v.iter().filter_map(|l| l.acao.as_deref()).all(|a| a == ACAO_MOSTRAR_IP || a == ACAO_PING_NA_TELA));
    }

    #[test]
    fn nothing_else_reaches_the_control_file() {
        for bad in ["tp #3; quit", "tp #", "execute /a b", "execute /", "connect 1.2.3.4", "eval x", "mod reload", "menu\nmod reload"] {
            assert!(!comando_permitido(bad), "{bad}");
        }
    }

    #[test]
    fn every_text_is_there_in_both_languages() {
        assert!(textos::TEXTOS.is_sorted_by_key(|t| t.0) && textos::TEXTOS.iter().all(|t| !t.1.is_empty() && !t.2.is_empty()));
        for modo in [Modo::Coop, Modo::Multiplayer] {
            for nota in [NOTA, NOTA_REDE, ""] {
                let e = ler(nota);
                let falta = |k: &str| { assert!(textos::TEXTOS.binary_search_by_key(&k, |t| t.0).is_ok(), "{k}"); k.to_owned() };
                linhas(modo, &e, &falta, &|k, _| falta(k));
                linhas_rede(&e, &falta, &|k, _| falta(k));
            }
        }
        assert_eq!(com("nenhum {0}/{1}", &["a", "b"]), "nenhum a/b");
    }
}
