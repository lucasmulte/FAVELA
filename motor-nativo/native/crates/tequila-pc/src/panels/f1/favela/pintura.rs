//! The menu as the FAVELA paints it: the logo and the groups across the top, the tabs in a column with their pictures, the rows of the tab, a
//! column with the row picked (its picture, its words, when it counts), and the keys or the buttons in hand at the foot. It paints what `look`'s
//! own view says ([`dmenu::MenuView`]).
//! (The measures and the look are those of FAVELA's older engine, `larp-gpu` `menu/look.rs`, GPL-3.0-or-later: a unit is a pixel at 1080 lines.)
use super::super::*;
use super::{Nosso, abas, acoes, aparencia, arte, desenho, fotos, letras, troca};
use crate::panels::f1::overlay::dfont::{Canvas, FAVELA_MEIO, Face, Rgb, mix};
use crate::panels::f1::overlay::dmenu::{Hit, Hits, MenuRow, MenuView, keep_places, wrapped};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

mod enfeites;
mod fundo;
mod grande;
mod grau;

use enfeites::Enfeite;
pub(super) use enfeites::{JANELINHA, MARCAR};
use fundo::FORA;
use grau::Grau;

const AMBAR: Rgb = (0xf3, 0xa5, 0x6c);
const FUNDO: Rgb = (0x15, 0x15, 0x1f);
/// The ground of a row, a tab, a list.
const PLACA: Rgb = (0x17, 0x18, 0x1b);
/// What a drawing beside the list stands on: [`PLACA`] over the glass, as near as one colour is.
pub(super) const CARTAO: Rgb = (0x1b, 0x1a, 0x22);
const TEXTO: Rgb = (0xff, 0xf2, 0xe9);
const TEXTO_2: Rgb = (0xc7, 0xb4, 0xb2);
const CONTORNO: Rgb = (0x66, 0x50, 0x5d);
const AVISO: Rgb = (0xff, 0xce, 0x92);
const BOM: Rgb = (0xa9, 0xd7, 0xb5);
const FOCO: Rgb = (0xff, 0xd0, 0x9a);
const ROSA: Rgb = (0xd6, 0x73, 0x7c);
const ESCURO: Rgb = (0x25, 0x18, 0x23);

/// The box, its margin, the column of tabs, and what is between the columns.
const LARGURA: f32 = 1480.0;
const ALTURA: f32 = 960.0;
const MARGEM: f32 = 24.0;
const COLUNA: f32 = 216.0;
const ENTRE: f32 = 18.0;
/// Where the columns begin, from the top of the box.
const CORPO: f32 = 127.0;
/// A row, a heading, what is between them, and what the search's words take over the list.
const LINHA: f32 = 40.0;
const TITULO: f32 = 28.0;
const VAO: f32 = 6.0;
const PROCURA: f32 = 50.0;
/// The values that show at once while one is chosen.
const VALORES: usize = 8;

/// The hints' keys: a name, an Xbox pad's pictures, a PlayStation pad's, and the keyboard's words.
pub(super) const BOTOES: &[(&str, &[&str], &[&str], &[&str])] = &[
    ("dpad", &["pad-dpad"], &["pad-dpad"], &["\u{2191}", "\u{2193}"]),
    ("lados", &["pad-dpad"], &["pad-dpad"], &["\u{2190}", "\u{2192}"]),
    ("a", &["pad-a"], &["ps-cruz"], &["Enter"]),
    ("b", &["pad-b"], &["ps-circulo"], &["Esc"]),
    ("x", &["pad-x"], &["ps-quadrado"], &["Del"]),
    ("y", &["pad-y"], &["ps-triangulo"], &["Y"]),
    ("atalho", &["pad-y"], &["ps-triangulo"], &["H"]),
    ("favorito", &[], &[], &["F"]),
    ("aba", &["pad-lb", "pad-rb"], &["ps-l1", "ps-r1"], &["Q", "E"]),
    ("grupo", &["pad-lt", "pad-rt"], &["ps-l2", "ps-r2"], &["1", "5"]),
    ("busca", &["pad-analogico-l3"], &["pad-analogico-l3"], &["Ctrl", "F"]),
    ("menu", &[], &[], &["F10"]),
];

/// The picture of the cap one letter is written on. (Those of the longer names have the letters alone, with no cap around them: they are drawn.)
pub(super) const TAMPA: &str = "tecla-tampa";

/// The pictures on the rows and the headings, and what else is not a tab's.
pub(super) const ENFEITES: &[&str] = &[
    "ctl-generico",
    "grupo-armas",
    "grupo-camera",
    "grupo-carros",
    "grupo-diversao",
    "grupo-favoritos",
    "grupo-gerar",
    "grupo-janela",
    "grupo-jogador",
    "grupo-lugares",
    "grupo-mundo",
    "grupo-personagem",
    "grupo-policia",
    "grupo-veiculo",
    "ic-aviso",
    "ic-busca",
    "ic-extremo",
    "ic-ok",
    "ic-reiniciar",
    "ic-sair-jogo",
    "ic-teclas",
    "selo-esperando",
    "selo-ligado",
];

/// A place on the canvas in units: left, top, right, bottom.
type Caixa = (f32, f32, f32, f32);

// ---------------------------------------------------------------- the list

/// How high a line of the list is with what is under it: a row, or a heading by its name. (One without a name takes no room.)
pub(in crate::panels::f1) fn alta(titulo: Option<&str>) -> f32 {
    match titulo {
        None => LINHA + VAO,
        Some("") => 0.0,
        Some(_) => TITULO + VAO,
    }
}

/// The first line the list shows and the furthest it goes down, of lines so high (`altas`) in `espaco`. The list stays where it was (`ficou`,
/// and whether the wheel put it there) while the row picked is all there to be seen: the pointer picks what it is over, and nothing may move
/// under it. Else it goes just far enough, and two lines more.
pub(in crate::panels::f1) fn topo(altas: &[f32], espaco: f32, ficou: Option<(usize, bool)>, escolhida: Option<usize>) -> (usize, usize) {
    // The first line of the list that has the one before `fim` as its last.
    let primeira = |fim: usize| {
        let (mut de, mut soma) = (fim, -VAO);
        while de > 0 && soma + altas[de - 1] <= espaco + 0.5 {
            de -= 1;
            soma += altas[de];
        }
        de.min(fim.saturating_sub(1))
    };
    let mais = primeira(altas.len());
    let fica = ficou.map_or(0, |f| f.0).min(mais);
    let Some(n) = escolhida.filter(|n| *n < altas.len() && !ficou.is_some_and(|f| f.1)) else { return (fica, mais) };
    let ate_ela = primeira(n + 1);
    let para = if n < fica {
        n.saturating_sub(2).max(ate_ela)
    } else if ate_ela > fica {
        primeira((n + 3).min(altas.len()))
    } else {
        fica
    };
    (para.min(n).min(mais), mais)
}

/// The room the list had when it was last painted, in units (its bits).
static ESPACO: AtomicU32 = AtomicU32::new(765f32.to_bits());

/// [`topo`] in the room there was at the last painting: for what moves about in the list.
pub(in crate::panels::f1) fn assenta(altas: &[f32], ficou: Option<(usize, bool)>, escolhida: Option<usize>) -> (usize, usize) {
    topo(altas, f32::from_bits(ESPACO.load(Relaxed)), ficou, escolhida)
}

// ---------------------------------------------------------------- what is painted

struct Aba {
    nome: String,
    /// Its number; none: the way into the search, which is no tab.
    numero: Option<usize>,
    icone: &'static str,
    marcas: &'static [&'static str],
}

/// All that is painted, read from the state under its lock.
struct Quadro {
    v: MenuView,
    /// What goes with each row of `v`.
    enfeites: Vec<Enfeite>,
    grupos: Vec<(String, usize)>,
    grupo: Option<usize>,
    abas: Vec<Aba>,
    dicas: Vec<(&'static str, String)>,
    /// The hints' keys: 0 the keyboard's, 1 an Xbox pad's, 2 a PlayStation's.
    com: usize,
    /// The buttons that open the menu, for a pad.
    abre: String,
    titulo: String,
    versao: &'static str,
    fps: String,
    /// The tab's picture, for a row that has none of its own.
    icone: &'static str,
    /// What is said of how the row picked stands, and when it counts (and whether that is at once).
    estado: Vec<(String, Rgb)>,
    vale: Option<(String, bool)>,
    /// The key a pad is on, among the letters of the search.
    letra: Option<usize>,
    /// The comparison picture of the row picked.
    foto: Option<fotos::Foto>,
    /// The player's pad, over the rows of its tab.
    grande: Option<desenho::Grande>,
}

/// What the notes of a row say, apart: how it stands, and when a change of it counts.
fn separa(s: &State, item: Option<Item>, notas: &[String]) -> (Vec<(String, Rgb)>, Option<(String, bool)>) {
    let (mut estado, mut vale) = (Vec::new(), None);
    let cor = if matches!(item, Some(Item::Trainer(_) | Item::TrainerVehicle(_) | Item::Favela(_))) { TEXTO_2 } else { FOCO };
    let quando = match item {
        Some(Item::Opt(o)) => Some(s.opts[o].when(s.live)),
        _ => None,
    };
    let dito_quando = quando.map(super::super::super::file::when_localized);
    for nota in notas {
        let (antes, depois) = nota.split_once('\t').unwrap_or((nota, ""));
        let (antes, depois) = (antes.trim(), depois.trim());
        // (That its first value is the game's own is said by the value.)
        if antes.starts_with("Select DLSS and use") || antes.is_empty() && [t("look.default.layer"), t("look.default.title")].contains(&depois) {
            continue;
        }
        if vale.is_none() && dito_quando.as_deref() == Some(antes) {
            vale = Some((antes.to_owned(), matches!(quando, Some(When::Now | When::Reset))));
        } else if vale.is_none() && antes == t("look.console.next") {
            vale = Some((antes.to_owned(), false));
        } else if !antes.is_empty() {
            estado.push((acoes::dito(antes), cor));
        }
        if !depois.is_empty() {
            estado.push((acoes::dito(depois), cor));
        }
    }
    let na_hora = matches!(item, Some(Item::Start(_) | Item::See | Item::Text | Item::Neural(_) | Item::Favela(Nosso::Combinacao | Nosso::Tempo | Nosso::Ajuste(_) | Nosso::Troca(troca::Linha::Pronto | troca::Linha::Faz | troca::Linha::Analogicos))));
    if vale.is_none() && na_hora && item.is_some_and(|i| values_of(s, &i).is_some()) {
        vale = Some((t("menu.effect.now").to_owned(), true));
    }
    (estado, vale)
}

/// The hints at the foot, as this menu's painting says them: what the arrows do too, and the way in and out at the end.
fn dicas(s: &State, item: Option<Item>, com: usize) -> Vec<(&'static str, String)> {
    let mut todas = acoes::dicas(s);
    let livre = !s.menu.look.ask_reset && s.menu.look.choosing.is_none() && !searching(s);
    if livre && let Some(n) = todas.iter().position(|(tecla, dica)| *tecla == "a" && dica == t("menu.hint.change_now")) {
        todas[n].1 = t("menu.hint.go").to_owned();
        todas.insert(n, ("lados", t("menu.hint.change").to_owned()));
    }
    if let Some(x) = todas.iter_mut().find(|(tecla, dica)| *tecla == "x" && dica == t("menu.hint.reset")) {
        x.1 = t("menu.hint.default").to_owned();
    }
    let de_guardar = matches!(item, Some(Item::Opt(_) | Item::Start(_) | Item::Trainer(_) | Item::Favela(Nosso::Fora(_))));
    if livre && com == 0 && de_guardar && let Some(n) = todas.iter().position(|(tecla, _)| *tecla == "aba") {
        todas.insert(n, ("favorito", t("menu.hint.pin").to_owned()));
    }
    todas.push(("menu", t("menu.hint.open").to_owned()));
    todas
}

/// Shows the menu as it stands, from the next picture on.
pub(in crate::panels::f1) fn mostra(s: &State, mut v: View) -> bool {
    let tabs = tabs(s);
    let numero = s.menu.look.tab.min(tabs.len() - 1);
    let aba = tabs[numero].name;
    let da_lista = super::super::super::tools::list_open();
    let linhas = rows(&tabs[numero]);
    let item = if da_lista { None } else { linhas.get(s.menu.look.row.get(numero).copied().unwrap_or(0).min(linhas.len().saturating_sub(1))).copied() };
    // (Letters as they are written: no capitals.)
    (v.expert, v.chinese) = (false, true);
    let procura = searching(s);
    let mut dv = darner_view(&v);
    let mut enfeites = if da_lista { Vec::new() } else { enfeites::das_linhas(s, &tabs, numero) };
    enfeites.resize(dv.rows.len(), Enfeite::default());
    for (linha, e) in dv.rows.iter_mut().zip(&mut enfeites) {
        match linha {
            MenuRow::Setting { label, value, tags, .. } => {
                *label = e.rotulo.take().unwrap_or_else(|| acoes::dito(label));
                *value = e.valor.take().unwrap_or_else(|| acoes::dito(value));
                // (What a setting costs and that it was changed is not said beside every row.)
                tags.retain(|(t, _)| t != "Changed" && !t.ends_with(" cost") && !(procura && e.lugar.as_ref().is_some_and(|l| *t == l.1)));
            }
            MenuRow::Heading(nome) => {
                if let Some(outro) = e.rotulo.take() {
                    *nome = outro;
                }
            }
        }
    }
    dv.values.iter_mut().for_each(|(v, _)| *v = acoes::dito(v));
    let (estado, vale) = separa(s, item, &v.notes);
    match item.filter(|_| aba == abas::INICIO).and_then(enfeites::sobre_da_casa) {
        Some((nome, sobre)) => (dv.about_title, dv.about) = (nome.to_owned(), sobre.to_owned()),
        None => dv.about = acoes::dito(&dv.about),
    }
    let com = match (v.pad, v.playstation) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    };
    let dicas = dicas(s, item, com);
    // Nothing was said just now: what waits for a restart, in all the tabs, and how to do that here.
    dv.note = match (&s.menu.note, &v.waiting) {
        (Some(nota), _) => acoes::dito(nota),
        (None, None) => String::new(),
        (None, Some(_)) if !dicas.iter().any(|(tecla, _)| *tecla == "y") => t("look.pending_restart").to_owned(),
        (None, Some(esperam)) => i18n_format("favela.pending_restart", &[&if com == 2 { "\u{25b3}" } else { "Y" }, &esperam.rows.len()]),
    };
    let em_casa = procura || aba == abas::INICIO;
    let grupo = if procura { Some(0) } else { abas::grupo_de(aba) };
    let primeira = |de: &[&str]| de.iter().find_map(|a| tabs.iter().position(|t| t.name == *a));
    let grupos = abas::GRUPOS.iter().filter_map(|(nome, de)| Some((t(nome).to_owned(), primeira(de)?))).collect();
    let nome_da = |aba: &'static str| t(if aba == SEARCH { "menu.tab.search" } else { aba }).to_owned();
    let mut abas: Vec<Aba> = tabs
        .iter()
        .enumerate()
        .filter(|(_, t_)| abas::grupo_de(t_.name) == grupo || procura && t_.name == SEARCH)
        .map(|(i, t_)| Aba { nome: nome_da(t_.name), numero: Some(i), icone: abas::icone(t_.name), marcas: enfeites::da_aba(t_.name) })
        .collect();
    if em_casa && !procura {
        abas.push(Aba { nome: nome_da(SEARCH), numero: None, icone: "ic-busca", marcas: &[] });
    }
    let grande = if aba == desenho::ABA && !da_lista {
        let da_vista = dv.rows.iter().enumerate().filter(|(_, r)| matches!(r, MenuRow::Setting { .. })).map(|(n, _)| n);
        desenho::grande(&linhas.iter().copied().zip(da_vista).collect::<Vec<_>>(), item)
    } else {
        None
    };
    acoes::pintou(aba, linhas);
    let (figuras, _, _) = crate::panels::f1::base::gpu::overlay::perf::live();
    let quadro = Quadro {
        enfeites,
        grupos,
        grupo,
        abas,
        dicas,
        com,
        abre: if com > 0 { tequila_input::favela_chord::label(tequila_input::favela_chord::chord(), com == 2) } else { String::new() },
        titulo: t("menu.title").to_owned(),
        versao: versao(),
        fps: figuras.map_or_else(String::new, |r| match r.generated {
            Some(todos) => format!("{todos:.0} ({:.0}) fps", r.fps),
            None => format!("{:.0} fps", r.fps),
        }),
        icone: abas::icone(aba),
        estado,
        vale,
        letra: letras::escolhida(s),
        foto: if da_lista || dv.question.is_some() || dv.picked == usize::MAX || grande.is_some() { None } else { fotos::agora(s) },
        grande,
        v: dv,
    };
    crate::panels::f1::base::gpu::overlay::show_painted(Arc::new(move |w, h| pinta(&quadro, w, h)));
    true
}

fn i18n_format(chave: &str, o_que: &[&dyn std::fmt::Display]) -> String {
    crate::panels::f1::base::core::i18n::format(chave, o_que)
}

/// The version the package says it is (`VERSAO.txt`, beside the program or in one of the two folders over it), once read.
pub(super) fn versao() -> &'static str {
    static VERSAO: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSAO.get_or_init(|| {
        let dita = std::env::var("FAVELA_VERSAO").ok().filter(|v| !v.trim().is_empty());
        let exe = std::env::current_exe().ok();
        let arte = std::env::var_os("LARP_MENU_ART").map(std::path::PathBuf::from);
        let pastas = arte.iter().flat_map(|p| p.ancestors().skip(1).take(1)).chain(exe.iter().flat_map(|e| e.ancestors().skip(1).take(3)));
        let lida = pastas.map(|p| p.join("VERSAO.txt")).find_map(|f| std::fs::read_to_string(f).ok());
        let linha = dita.or_else(|| lida?.lines().next().map(str::to_owned)).unwrap_or_default();
        // "favela-0.6.33-1": the number alone.
        let numero = linha.trim_start_matches('\u{feff}').trim().trim_start_matches("favela-").split('-').next().unwrap_or_default().to_owned();
        if numero.starts_with(|c: char| c.is_ascii_digit()) && numero.len() < 24 { numero } else { String::new() }
    })
}

// ---------------------------------------------------------------- the canvas

/// The canvas with its scale: every place in units.
struct Tela {
    c: Canvas,
    k: f32,
    letra: f32,
}

impl Tela {
    fn px(&self, v: f32) -> f32 {
        v * self.k
    }

    fn face(&self, tamanho: f32) -> Face {
        Face { name: FAVELA_MEIO, px: (tamanho * self.k * self.letra).round().max(8.0) as u32, bold: false }
    }

    /// A text with its middle at `meio`; its width in units.
    fn texto(&mut self, x: f32, meio: f32, texto: &str, face: Face, cor: Rgb, da_direita: bool) -> f32 {
        let (x, meio) = (self.px(x).round() as i32, self.px(meio).round() as i32);
        self.c.text_mid(x, meio, texto, face, cor, da_direita) as f32 / self.k
    }

    /// The same, cut to `espaco` units.
    fn cabe(&mut self, x: f32, meio: f32, texto: &str, face: Face, cor: Rgb, da_direita: bool, espaco: f32) -> f32 {
        let espaco = self.px(espaco.max(0.0)).ceil() as i32;
        if self.c.text_width(texto, face) <= espaco {
            return self.texto(x, meio, texto, face, cor, da_direita);
        }
        let ponto = self.c.text_width("\u{2026}", face);
        let curto = format!("{}\u{2026}", self.c.fitted(texto, face, (espaco - ponto).max(0)).trim_end());
        self.texto(x, meio, &curto, face, cor, da_direita)
    }

    /// The same in the middle of `caixa`.
    fn no_meio(&mut self, caixa: Caixa, texto: &str, face: Face, cor: Rgb) {
        let espaco = caixa.2 - caixa.0;
        let usa = self.largura(texto, face).min(espaco);
        self.cabe(caixa.0 + (espaco - usa) / 2.0, (caixa.1 + caixa.3) / 2.0, texto, face, cor, false, espaco);
    }

    fn largura(&mut self, texto: &str, face: Face) -> f32 {
        self.c.text_width(texto, face) as f32 / self.k
    }

    /// The first of `tamanhos` in which the text is no wider than `espaco`, else the last.
    fn encolhe(&mut self, texto: &str, tamanhos: &[f32], espaco: f32) -> Face {
        let mut face = self.face(tamanhos[0]);
        for tamanho in tamanhos {
            face = self.face(*tamanho);
            if self.largura(texto, face) <= espaco {
                break;
            }
        }
        face
    }

    fn placa(&mut self, (x0, y0, x1, y1): Caixa, raio: f32, cor: Rgb, alfa: f32) {
        let k = self.k;
        self.c.round_rect((x0 * k, y0 * k, x1 * k, y1 * k), raio * k, cor, cor, alfa, None);
    }

    /// The edge of a box, inside it.
    fn borda(&mut self, (x0, y0, x1, y1): Caixa, raio: f32, grossa: f32, cor: Rgb, alfa: f32) {
        let k = self.k;
        self.c.round_rect((x0 * k, y0 * k, x1 * k, y1 * k), raio * k, cor, cor, alfa, Some((grossa * k).max(1.0)));
    }

    /// What the cursor is on: a ring around it.
    fn anel(&mut self, (x0, y0, x1, y1): Caixa, raio: f32) {
        self.borda((x0 - 4.0, y0 - 4.0, x1 + 4.0, y1 + 4.0), raio + 4.0, 2.0, FOCO, 1.0);
    }

    /// A picture `larga` by `alta` with its middle at `meio`.
    fn figura(&mut self, nome: &str, x: f32, meio: f32, (larga, alta): (f32, f32), alfa: f32) -> bool {
        let k = self.k;
        let Some(f) = arte::figura(nome, (alta * k).round() as u32) else { return false };
        let y = meio - alta / 2.0;
        // (A mark is white in its file: it has the colour of the words beside it.)
        let tinta = arte::MARCAS.contains(&nome).then_some(TEXTO_2);
        self.c.imagem(&f.texels, f.tamanho, ((x * k).round(), (y * k).round(), (larga * k).round(), (alta * k).round()), alfa, tinta);
        true
    }

    fn lugar(&self, (x0, y0, x1, y1): Caixa) -> [u32; 4] {
        [x0, y0, x1, y1].map(|v| self.px(v).max(0.0) as u32)
    }

    /// How far left `‹` or right `›` of its middle a chevron opens.
    fn seta(&mut self, (x, y): (f32, f32), para_a_direita: bool) {
        let k = self.k;
        let lado = if para_a_direita { -4.0 } else { 4.0 };
        let ponta = ((x - lado) * k, y * k);
        for alto in [-7.0, 7.0] {
            self.c.traco(((x + lado) * k, (y + alto) * k), ponta, 3.0 * k, TEXTO, 1.0);
        }
    }

    /// A key of the keyboard at `x`, 18 high: the room it took.
    fn tecla(&mut self, x: f32, meio: f32, tecla: &str) -> f32 {
        let uma_letra = tecla.chars().count() == 1 && tecla.is_ascii();
        if uma_letra && self.figura(TAMPA, x, meio, (18.0, 18.0), 1.0) {
            let face = self.face(10.0);
            self.no_meio((x, meio - 9.6, x + 18.0, meio + 9.0), tecla, face, TEXTO_2);
            return 18.0;
        }
        let face = self.face(12.0);
        let larga = (self.largura(tecla, face) + 10.0).max(17.0);
        let caixa = (x, meio - 8.5, x + larga, meio + 8.5);
        self.borda(caixa, 4.0, 1.5, TEXTO_2, 1.0);
        self.no_meio(caixa, tecla, face, TEXTO_2);
        larga
    }

    /// The keys or the buttons of a hint at `x`: the room they took.
    fn botoes(&mut self, x: f32, meio: f32, nome: &str, q: &Quadro) -> f32 {
        let Some((_, xbox, ps, teclado)) = BOTOES.iter().find(|b| b.0 == nome) else { return 0.0 };
        let mut at = x;
        if q.com > 0 {
            for figura in if q.com == 2 { *ps } else { *xbox } {
                if self.figura(figura, at + 3.0, meio, (18.0, 18.0), 1.0) {
                    at += 24.0;
                }
            }
            if at > x {
                return at - x;
            }
        }
        if nome == "menu" && !q.abre.is_empty() {
            return 6.0 + self.tecla(x + 3.0, meio, &q.abre);
        }
        for tecla in *teclado {
            at += 6.0 + self.tecla(at + 3.0, meio, tecla);
        }
        at - x
    }

    /// Whole words in lines of `espaco` units, and the lines the text itself has.
    fn em_linhas(&mut self, texto: &str, face: Face, espaco: f32) -> Vec<String> {
        let espaco = self.px(espaco) as i32;
        texto.split('\n').filter(|p| !p.trim().is_empty()).flat_map(|p| wrapped(&mut self.c, p, face, espaco)).collect()
    }

    /// The bar beside a list that is longer than its place.
    fn rolagem(&mut self, (x0, y0, x1, y1): Caixa, onde: f32, parte: f32) {
        let raio = (x1 - x0) / 2.0;
        self.placa((x0, y0, x1, y1), raio, TEXTO, 0.12);
        let alto = ((y1 - y0) * parte.clamp(0.0, 1.0)).max(32.0).min(y1 - y0);
        let y = y0 + (y1 - y0 - alto) * onde.clamp(0.0, 1.0);
        self.placa((x0, y, x1, y + alto), raio, TEXTO_2, 1.0);
    }
}

/// Where the parts of the menu are, in units of the canvas.
struct Lugares {
    dentro: Caixa,
    /// The line over the foot, and the foot's own top.
    risco: f32,
    pe: f32,
    /// The column of tabs, the list, and the column of what is picked where there is room for it.
    abas: Caixa,
    lista: Caixa,
    direita: Option<Caixa>,
}

/// The menu for a picture `w` by `h`: its size and its pixels. (Where its parts are is kept for the clicks.)
fn pinta(q: &Quadro, w: u32, h: u32) -> Option<(u32, u32, Vec<[u8; 4]>)> {
    if w < 320 || h < 240 {
        return None;
    }
    arte::letras();
    let (fw, fh) = (w as f32, h as f32);
    let quer = (fh / 1080.0).clamp(1.0, 3.0) * aparencia::tamanho(q.v.scale) as f32 / 100.0;
    let k = quer.min(fw / 850.0).min(fh / 470.0);
    let (mut largura, mut altura) = (LARGURA.min(fw / k - 32.0), ALTURA.min(fh / k - 32.0));
    // (Where there is no room for the third column the box is no wider than the two need.)
    let tres = largura - 2.0 * MARGEM >= 1000.0;
    if !tres {
        (largura, altura) = (largura.min(1040.0), altura.min(800.0));
    }
    let (cw, ch) = (((largura + 2.0 * FORA) * k).round() as u32, ((altura + 2.0 * FORA) * k).round() as u32);
    let mut t_ = Tela { c: Canvas::new(cw, ch)?, k, letra: q.v.text.clamp(0.88, 1.15) };
    let cobre = 100 - aparencia::transparencia(q.v.see);
    t_.c.chao(&fundo::feito(cw, ch, k, cobre));

    // The foot from below: the keys, and over them what was said.
    let caixa = (FORA, FORA, FORA + largura, FORA + altura);
    let dentro = (caixa.0 + MARGEM, caixa.1 + MARGEM, caixa.2 - MARGEM, caixa.3 - MARGEM);
    let face = t_.face(15.0);
    // (With the pad drawn there is no third column: what the row picked is stands at the foot, always in as much room, so that nothing moves.)
    let grande = q.grande.as_ref().filter(|_| tres);
    let (recado, cor) = match (&q.v.note, tres && grande.is_none()) {
        (nota, _) if !nota.is_empty() => (nota.clone(), AVISO),
        (_, true) => (String::new(), TEXTO_2),
        (_, false) => (em_uma(q), TEXTO_2),
    };
    let mut recado = t_.em_linhas(&recado, face, dentro.2 - dentro.0);
    if grande.is_some() && recado.len() > 2 {
        recado.truncate(2);
        recado[1].push('\u{2026}');
    }
    recado.truncate(3);
    let passo = 20.0 * t_.letra.max(1.0);
    let do_recado = match (recado.len(), grande.is_some()) {
        (_, true) => 2.0 * passo + 8.0,
        (0, false) => 0.0,
        (linhas, false) => linhas as f32 * passo + 8.0,
    };
    let pe = dentro.3 - 22.0 - do_recado;
    let corpo = (caixa.1 + CORPO, pe - 22.0);
    let coluna = COLUNA.min((dentro.2 - dentro.0) * 0.35);
    let lista_x = dentro.0 + coluna + ENTRE;
    let direita = (tres && grande.is_none()).then(|| (dentro.2 - ((dentro.2 - dentro.0) * 0.52 - 264.0).clamp(360.0, 480.0), corpo.0, dentro.2, corpo.1));
    let mut onde = Lugares {
        dentro,
        risco: pe - 10.0,
        pe,
        abas: (dentro.0, corpo.0, dentro.0 + coluna, corpo.1),
        lista: (lista_x, corpo.0, direita.map_or(dentro.2, |d| d.0 - ENTRE), corpo.1),
        direita,
    };
    // (Under words that stand on little glass there is some ground of their own.)
    let ralo = fundo::vidro(cobre) <= 0.62;

    let mut hits = Hits::default();
    cabeca(&mut t_, q, &onde, &mut hits);
    coluna_das_abas(&mut t_, q, &onde, &mut hits);
    if let Some(g) = grande {
        let (do_desenho, da_lista) = grande::reparte(onde.lista);
        onde.lista = da_lista;
        grande::pinta(&mut t_, g, do_desenho, &mut hits);
    }
    let escolhida = lista(&mut t_, q, &onde, ralo, &mut hits);
    da_escolhida(&mut t_, q, &onde);
    t_.placa((dentro.0, onde.risco, dentro.2, onde.risco + 1.0), 0.0, CONTORNO, 0.7);
    for (n, parte) in recado.iter().enumerate() {
        t_.texto(dentro.0, onde.pe + 11.0 + n as f32 * passo, parte, face, cor, false);
    }
    rodape(&mut t_, q, &onde, &mut hits);
    if let Some(agora) = q.v.choosing {
        escolha(&mut t_, q, agora, &onde, escolhida, &mut hits);
    }
    if q.v.question.is_some() {
        pergunta(&mut t_, q, caixa, &mut hits);
    }

    crate::panels::f1::overlay::MENU_DOCK.store(0, Relaxed);
    hits.output = (w, h);
    hits.at = crate::panels::f1::overlay::middle_at((cw, ch), (w, h));
    keep_places(hits);
    Some((cw, ch, t_.c.vidro()))
}

/// What the row picked is, all in one text: where there is no column for it.
fn em_uma(q: &Quadro) -> String {
    let mut texto = q.v.about.replace('\n', " ");
    for parte in q.estado.iter().map(|e| &e.0).chain(q.vale.as_ref().map(|v| &v.0)) {
        if !texto.is_empty() {
            texto.push_str(if texto.trim_end().ends_with(['.', '!', '?', ':', ')', '\u{3002}']) { " " } else { ". " });
        }
        texto.push_str(parte);
    }
    texto
}

/// The logo, the title, the picture rate; the groups under them.
fn cabeca(t_: &mut Tela, q: &Quadro, onde: &Lugares, hits: &mut Hits) {
    let (x0, y0, x1, _) = onde.dentro;
    let meio = y0 + 20.0;
    // (The logo is five times as wide as high.)
    let mut x = x0;
    if t_.figura(arte::LOGO, x, meio, (180.0, 36.0), 1.0) {
        x += 192.0;
    } else {
        let face = t_.face(26.0);
        x += t_.texto(x, meio, "FAVELA", face, AMBAR, false) + 12.0;
    }
    if !q.versao.is_empty() {
        let face = t_.face(13.0);
        t_.texto(x, meio, q.versao, face, TEXTO_2, false);
    }
    let face = t_.face(17.0);
    let fim = x1 - t_.texto(x1, meio, &q.titulo, face, TEXTO_2, true) - 16.0;
    if !q.fps.is_empty() {
        let face = t_.face(15.0);
        t_.texto(fim, meio, &q.fps, face, BOM, true);
    }

    // The groups, between a pad's triggers.
    let (y0, y1) = (y0 + 50.0, y0 + 88.0);
    let meio = (y0 + y1) / 2.0;
    let gatilhos: &[&str] = match (q.com, BOTOES.iter().find(|b| b.0 == "grupo")) {
        (1, Some((_, xbox, ..))) => *xbox,
        (2, Some((_, _, ps, _))) => *ps,
        _ => &[],
    };
    let do_lado = if gatilhos.is_empty() { 0.0 } else { 32.0 };
    let (mut face, mut ar) = (t_.face(17.0), 18.0);
    let todos = |t_: &mut Tela, face: Face, ar: f32| q.grupos.iter().map(|(nome, _)| t_.largura(nome, face) + 2.0 * ar).sum::<f32>();
    if todos(t_, face, ar) > x1 - x0 - 2.0 * do_lado {
        (face, ar) = (t_.face(14.0), 10.0);
    }
    let mut x = x0 + do_lado;
    if let [esquerdo, ..] = gatilhos {
        t_.figura(esquerdo, x0, meio, (24.0, 24.0), 1.0);
    }
    for (i, (nome, aba)) in q.grupos.iter().enumerate() {
        let este = q.grupo == Some(i);
        let largura = t_.largura(nome, face) + 2.0 * ar;
        let caixa = (x, y0, x + largura, y1);
        // (The pointer over a tab of the column names the same number: only a group that is not the one shown lights up here.)
        if !este && q.v.hover_tab == Some(*aba) {
            t_.placa(caixa, 8.0, TEXTO, 0.09);
        }
        t_.texto(x + ar, meio, nome, face, if este { TEXTO } else { TEXTO_2 }, false);
        if este {
            t_.placa((x + ar / 2.0, y1 - 4.0, x + largura - ar / 2.0, y1 - 1.0), 1.5, AMBAR, 1.0);
        }
        hits.tabs.push((*aba, t_.lugar(caixa)));
        x += largura;
    }
    if let [_, direito, ..] = gatilhos {
        t_.figura(direito, x + 8.0, meio, (24.0, 24.0), 1.0);
    }
    t_.placa((x0, y1, x1, y1 + 1.0), 0.0, CONTORNO, 0.7);
}

/// The letters a pad writes the search with, where the tabs were.
fn teclado(t_: &mut Tela, escolhida: usize, (x0, y0, x1, _): Caixa) {
    const ENTRE_TECLAS: f32 = 4.0;
    const ALTA: f32 = 40.0;
    for n in 0..letras::TOTAL {
        let (fila, coluna, colunas) = letras::lugar(n);
        let largura = (x1 - x0 - ENTRE_TECLAS * (colunas - 1) as f32) / colunas as f32;
        let (x, y) = (x0 + coluna as f32 * (largura + ENTRE_TECLAS), y0 + fila as f32 * (ALTA + ENTRE_TECLAS));
        let caixa = (x, y, x + largura, y + ALTA);
        let esta = n == escolhida;
        t_.placa(caixa, 7.0, if esta { (0x42, 0x34, 0x37) } else { (0x2b, 0x28, 0x2f) }, 1.0);
        t_.borda(caixa, 7.0, if esta { 2.0 } else { 1.0 }, if esta { FOCO } else { CONTORNO }, 1.0);
        let nome = letras::nome(n);
        let face = if colunas > 3 { t_.face(17.0) } else { t_.encolhe(&nome, &[13.0, 12.0, 11.0, 10.0], largura - 6.0) };
        t_.no_meio((x + 3.0, y, x + largura - 3.0, y + ALTA), &nome, face, TEXTO);
    }
}

/// The group's tabs, one under another.
fn coluna_das_abas(t_: &mut Tela, q: &Quadro, onde: &Lugares, hits: &mut Hits) {
    let (x0, y0, x1, y1) = onde.abas;
    if let Some(escolhida) = q.letra {
        return teclado(t_, escolhida, onde.abas);
    }
    let passo = ((y1 - y0) / q.abas.len().max(1) as f32).clamp(30.0, 50.0);
    for (n, aba) in q.abas.iter().enumerate() {
        let y = y0 + n as f32 * passo;
        let caixa = (x0, y, x1, y + passo - 6.0);
        let meio = (caixa.1 + caixa.3) / 2.0;
        let esta = aba.numero == Some(q.v.tab);
        t_.placa(caixa, 10.0, PLACA, if esta { 1.0 } else { 0.45 });
        if esta {
            t_.borda(caixa, 10.0, 1.5, AMBAR, 1.0);
        } else if aba.numero.is_some() && q.v.hover_tab == aba.numero {
            t_.placa(caixa, 8.0, TEXTO, 0.09);
        }
        let x = if t_.figura(aba.icone, x0 + 14.0, meio, (24.0, 24.0), if esta { 1.0 } else { 0.7 }) { x0 + 48.0 } else { x0 + 16.0 };
        let das_marcas = aba.marcas.len() as f32 * 20.0 + if aba.marcas.is_empty() { 0.0 } else { 2.0 };
        let mut espaco = x1 - 8.0 - x;
        // (The marks are there where the whole name is too.)
        let todos: &[f32] = if passo < 38.0 { &[14.0, 13.0, 12.0] } else { &[16.0, 15.0, 14.0, 13.0, 12.0] };
        let com_marcas = t_.encolhe(&aba.nome, todos, espaco - das_marcas);
        let cabem = !aba.marcas.is_empty() && t_.largura(&aba.nome, com_marcas) <= espaco - das_marcas;
        let face = if cabem { com_marcas } else { t_.encolhe(&aba.nome, todos, espaco) };
        if cabem {
            espaco -= das_marcas;
        }
        let mut x = x + t_.cabe(x, meio, &aba.nome, face, if esta { TEXTO } else { TEXTO_2 }, false, espaco) + 6.0;
        if cabem {
            for marca in aba.marcas {
                t_.figura(marca, x, meio, (16.0, 16.0), if esta { 0.78 } else { 0.55 });
                x += 20.0;
            }
        }
        match aba.numero {
            Some(n) => hits.tabs.push((n, t_.lugar(caixa))),
            None => hits.shortcuts.push((Hit::Search, t_.lugar(caixa))),
        }
    }
}

fn cor_da_marca(marca: dmenu::Mark) -> Rgb {
    match marca {
        dmenu::Mark::Good => BOM,
        dmenu::Mark::Warn => AVISO,
        dmenu::Mark::Bad => ROSA,
        dmenu::Mark::Info => AMBAR,
        dmenu::Mark::Quiet => TEXTO_2,
    }
}

/// The search's words over the list.
fn palavras(t_: &mut Tela, q: &Quadro, caixa: Caixa) {
    t_.placa(caixa, 10.0, FUNDO, 0.85);
    t_.borda(caixa, 10.0, 1.5, AMBAR, 1.0);
    let meio = (caixa.1 + caixa.3) / 2.0;
    t_.figura("ic-busca", caixa.0 + 14.0, meio, (20.0, 20.0), 1.0);
    let (x, face) = (caixa.0 + 44.0, t_.face(17.0));
    let escritas = q.v.search.as_deref().unwrap_or_default();
    let espaco = caixa.2 - 20.0 - x;
    let usa = if escritas.is_empty() {
        let exemplo = t_.face(15.0);
        t_.cabe(x + 6.0, meio, t("favela.search.empty"), exemplo, mix(FUNDO, TEXTO_2, 0.75), false, espaco);
        0.0
    } else {
        // (Of a long one, its end is what is being written.)
        let mut de = 0;
        while t_.largura(&escritas[de..], face) > espaco {
            de += escritas[de..].chars().next().map_or(1, char::len_utf8);
        }
        t_.texto(x, meio, &escritas[de..], face, TEXTO, false)
    };
    t_.placa((x + usa + 2.0, meio - 11.0, x + usa + 4.0, meio + 11.0), 1.0, FOCO, 1.0);
}

/// The steps of a scale under its value: `x1` is where they end.
fn degraus(t_: &mut Tela, g: Grau, x1: f32, y: f32, esta: bool) {
    const LARGA: f32 = 112.0;
    const ALTA: f32 = 4.0;
    const MAIS: usize = 12;
    // (In whole pixels, so that each is as wide and as sharp as the next.)
    let k = t_.k;
    let (alta, vao) = ((ALTA * k).round().max(2.0), (3.0 * k).round().max(1.0));
    let (fim, y) = ((x1 * k).round(), (y * k).round());
    let toda = (LARGA * k).round();
    let raio = 1.5 * k;
    let (cheia, vazia) = (if esta { 1.0 } else { 0.8 }, if esta { 0.24 } else { 0.18 });
    let c = &mut t_.c;
    // The one the game's own value is on: only its edge.
    let marcado = |c: &mut Canvas, x: f32, larga: f32| {
        let caixa = (x, y - 1.0, x + larga, y + alta + 1.0);
        c.round_rect(caixa, raio + 1.0, FUNDO, FUNDO, 1.0, None);
        c.round_rect(caixa, raio + 1.0, AMBAR, AMBAR, cheia, Some((1.2 * k).max(1.0)));
    };
    if g.passos > MAIS {
        let x = fim - toda;
        c.round_rect((x, y, fim, y + alta), raio, TEXTO, TEXTO, vazia, None);
        if let Some(em) = g.em {
            let ate = (toda * (em + 1) as f32 / g.passos as f32).round();
            if g.contorno {
                let larga = (toda / g.passos as f32).max(alta * 1.5).round();
                marcado(c, (x + ate - larga).max(x), larga);
            } else {
                c.round_rect((x, y, x + ate.max(alta), y + alta), raio, AMBAR, AMBAR, cheia, None);
            }
        }
        return;
    }
    let passo = ((toda + vao) / g.passos as f32).floor();
    let mut x = fim - (passo * g.passos as f32 - vao);
    for n in 0..g.passos {
        let larga = passo - vao;
        match g.em {
            Some(em) if g.contorno && em == n => marcado(c, x, larga),
            Some(em) if !g.contorno && n <= em => c.round_rect((x, y, x + larga, y + alta), raio, AMBAR, AMBAR, cheia, None),
            _ => c.round_rect((x, y, x + larga, y + alta), raio, TEXTO, TEXTO, vazia, None),
        }
        x += passo;
    }
}

/// The rows of the tab. Where the one picked is, if it is there to be seen.
fn lista(t_: &mut Tela, q: &Quadro, onde: &Lugares, ralo: bool, hits: &mut Hits) -> Option<Caixa> {
    let (x0, mut y0, x1, y1) = onde.lista;
    if q.v.search.is_some() {
        palavras(t_, q, (x0, y0, x1 - 12.0, y0 + LINHA));
        y0 += PROCURA;
    }
    let espaco = (y1 - y0).max(LINHA);
    ESPACO.store(espaco.to_bits(), Relaxed);
    let altura = |(r, e): (&MenuRow, &Enfeite)| match r {
        MenuRow::Heading(nome) => alta(Some(nome)),
        MenuRow::Setting { label, .. } if e.grupo => alta(Some(label)),
        MenuRow::Setting { .. } => alta(None),
    };
    let altas: Vec<f32> = q.v.rows.iter().zip(&q.enfeites).map(altura).collect();
    let (primeira, mais) = topo(&altas, espaco, q.v.top, (q.v.picked < altas.len()).then_some(q.v.picked));
    let fim = if mais > 0 { x1 - 30.0 } else { x1 - 12.0 };
    let mut escolhida = None;
    let mut y = y0;
    for (n, (linha, e)) in q.v.rows.iter().zip(&q.enfeites).enumerate().skip(primeira) {
        if y + altas[n] - VAO > y1 + 0.5 {
            break;
        }
        match linha {
            MenuRow::Heading(nome) if nome.is_empty() => {}
            MenuRow::Setting { label: nome, .. } if e.grupo => {
                let meio = y + TITULO - 9.0;
                let caixa = (x0, meio - 15.0, fim, meio + 15.0);
                if n == q.v.picked {
                    t_.placa(caixa, 10.0, PLACA, 1.0);
                    t_.anel(caixa, 10.0);
                    escolhida = Some(caixa);
                }
                let x = if !e.icone.is_empty() && t_.figura(e.icone, x0 + 6.0, meio, (18.0, 18.0), 1.0) { x0 + 32.0 } else { x0 + 6.0 };
                let face = t_.face(15.0);
                t_.cabe(x, meio, nome, face, AMBAR, false, fim - x);
                hits.rows.push((n, t_.lugar(caixa), None, None));
            }
            MenuRow::Heading(nome) => {
                let meio = y + TITULO - 9.0;
                let x = if !e.icone.is_empty() && t_.figura(e.icone, x0 + 6.0, meio, (18.0, 18.0), 1.0) { x0 + 32.0 } else { x0 + 6.0 };
                let face = t_.face(15.0);
                t_.cabe(x, meio, nome, face, AMBAR, false, fim - x);
            }
            MenuRow::Setting { .. } => {
                let caixa = (x0, y, fim, y + LINHA);
                let esta = n == q.v.picked;
                if ralo {
                    t_.placa(caixa, 10.0, FUNDO, 0.55);
                }
                t_.placa(caixa, 10.0, PLACA, if esta { 1.0 } else { 0.45 });
                let (volta, marcas) = uma_linha(t_, linha, e, caixa, esta);
                if esta {
                    t_.anel(caixa, 10.0);
                    escolhida = Some(caixa);
                }
                hits.rows.push((n, t_.lugar(caixa), volta, marcas));
            }
        }
        y += altas[n];
    }
    // How far down the list is.
    if mais > 0 {
        let toda = altas.iter().sum::<f32>() - VAO;
        t_.rolagem((x1 - 16.0, y0, x1 - 8.0, y1), primeira as f32 / mais as f32, espaco / toda);
    }
    if q.v.search.as_ref().is_some_and(|p| !p.trim().is_empty()) && !q.v.rows.iter().any(|r| matches!(r, MenuRow::Setting { .. })) {
        let face = t_.face(16.0);
        t_.cabe(x0 + 6.0, y + 24.0, t("search.nothing"), face, TEXTO_2, false, fim - x0);
    }
    escolhida
}

type Vao = Option<(u32, u32)>;

/// What is on a row, over its ground: how wide its left arrow and its shortcut's words are, for the clicks.
fn uma_linha(t_: &mut Tela, linha: &MenuRow, e: &Enfeite, (x0, y0, x1, y1): Caixa, esta: bool) -> (Vao, Vao) {
    const PALAVRAS: [f32; 4] = [17.0, 15.0, 14.0, 13.0];
    let MenuRow::Setting { label, value, tone, toggle, dim, tags, kind, .. } = linha else { return (None, None) };
    let meio = (y0 + y1) / 2.0;
    let escolhe = !*dim && *kind == dmenu::RowKind::Plain && (toggle.is_some() || matches!(tone, dmenu::Tone::Choice | dmenu::Tone::Off));
    let mut x = x0 + 16.0;
    if !e.icone.is_empty() && t_.figura(e.icone, x, meio, (20.0, 20.0), 1.0) {
        x += 28.0;
    }
    let da_marca = if e.marca.is_empty() { 0.0 } else { 26.0 };
    // The value, in at least half of the row, and in what the name leaves where that is more.
    let direita = x1 - 52.0;
    let face = t_.face(PALAVRAS[0]);
    let do_nome = t_.largura(label, face) + da_marca;
    let do_valor = (direita - x - do_nome - 62.0).max((x1 - x0) * 0.45);
    let face = t_.encolhe(value, &PALAVRAS, do_valor);
    let cor = match (*dim, esta) {
        (true, true) => mix(PLACA, TEXTO_2, 0.9),
        (true, false) => mix(PLACA, TEXTO_2, 0.62),
        (false, true) => AMBAR,
        (false, false) => TEXTO_2,
    };
    let com_grau = e.grau.filter(|_| !*dim);
    let y_do_valor = if com_grau.is_some() { meio - 4.0 } else { meio };
    let mut esquerda = direita - t_.cabe(direita, y_do_valor, value, face, cor, true, do_valor);
    if let Some(g) = com_grau {
        degraus(t_, g, direita, y0 + 31.0, esta);
        esquerda = esquerda.min(direita - 112.0);
    }
    // Its arrows: there where the cursor is; their room, always.
    let mut volta = None;
    let fim_da_seta = esquerda - 4.0;
    if escolhe && esta {
        for (caixa, para_a_direita) in [((x1 - 48.0, meio - 18.0, x1 - 8.0, meio + 18.0), true), ((fim_da_seta - 40.0, meio - 18.0, fim_da_seta, meio + 18.0), false)] {
            t_.placa(caixa, 8.0, TEXTO, 0.05);
            t_.seta(((caixa.0 + caixa.2) / 2.0, meio), para_a_direita);
        }
        volta = Some((t_.px(fim_da_seta - 40.0).max(0.0) as u32, t_.px(fim_da_seta) as u32));
    }
    let mut fim = fim_da_seta - 46.0;
    for selo in e.selos.iter().rev() {
        if t_.figura(selo, fim - 18.0, meio, (18.0, 18.0), 1.0) {
            fim -= 24.0;
        }
    }
    // (The shortcut of a mod, by its keys.)
    let mut marcas: Vao = None;
    let miudo = t_.face(13.0);
    // (As much as the name leaves.)
    let das_marcas = (fim - x - do_nome - 14.0).max(170.0);
    for (texto, marca) in tags {
        let largura = t_.cabe(fim, meio, texto, miudo, cor_da_marca(*marca), true, das_marcas);
        let ate = marcas.map_or_else(|| t_.px(fim) as u32, |m| m.1);
        marcas = Some((t_.px(fim - largura).max(0.0) as u32, ate));
        fim -= largura + 12.0;
    }
    // The name, and beside it whose the option is or where it is.
    let espaco = fim - x - da_marca;
    let face = t_.encolhe(label, &PALAVRAS, espaco);
    let cor = if *dim { mix(PLACA, TEXTO_2, if esta { 0.9 } else { 0.62 }) } else { TEXTO };
    x += t_.cabe(x, meio, label, face, cor, false, espaco);
    if !e.marca.is_empty() {
        t_.figura(e.marca, x + 8.0, meio, (18.0, 18.0), 0.78);
        x += da_marca;
    }
    if let Some((todo, so_a_aba)) = &e.lugar {
        let face = t_.face(13.0);
        for lugar in [todo, so_a_aba] {
            if t_.largura(lugar, face) <= fim - x - 14.0 {
                t_.texto(x + 14.0, meio, lugar, face, TEXTO_2, false);
                break;
            }
        }
    }
    (volta, marcas)
}

/// What is said of the row picked, in lines: each with its height, its letters and its colour; and what is under each part.
fn dizeres(t_: &mut Tela, q: &Quadro, espaco: f32, menos: f32) -> (Vec<(String, f32, Face, Rgb)>, f32) {
    let mut linhas = Vec::new();
    let mut altura = 0.0;
    let partes = std::iter::once((q.v.about_title.as_str(), 20.0, TEXTO, 8.0))
        .chain(std::iter::once((q.v.about.as_str(), 15.0, TEXTO_2, 8.0)))
        .chain(q.estado.iter().map(|(texto, cor)| (texto.as_str(), 14.0, *cor, 6.0)))
        .chain(q.vale.iter().map(|(texto, na_hora)| (texto.as_str(), 13.0, if *na_hora { BOM } else { AVISO }, 0.0)));
    for (texto, tamanho, cor, sob) in partes {
        let face = t_.face(tamanho - menos);
        let alta = (tamanho - menos) * 4.0 / 3.0 * t_.letra;
        let em_linhas = t_.em_linhas(texto, face, espaco);
        let ultima = em_linhas.len();
        for (n, linha) in em_linhas.into_iter().enumerate() {
            let alta = if n + 1 == ultima { alta + sob } else { alta };
            altura += alta;
            linhas.push((linha, alta, face, cor));
        }
    }
    (linhas, altura)
}

/// The column at the right: the picture of the row picked with its levels, or the tab's; what it is; when it counts.
fn da_escolhida(t_: &mut Tela, q: &Quadro, onde: &Lugares) {
    let Some(caixa) = onde.direita else { return };
    t_.placa(caixa, 10.0, PLACA, 0.45);
    let (x0, mut y, x1, fim) = (caixa.0 + 14.0, caixa.1 + 14.0, caixa.2 - 14.0, caixa.3 - 14.0);
    let largo = x1 - x0;
    if q.v.about_title.is_empty() && q.v.about.is_empty() {
        return;
    }
    // The picture is as large as the words leave it: made smaller first, then without it.
    let miudo = t_.face(12.0);
    let nota = q.foto.as_ref().map_or_else(Vec::new, |f| t_.em_linhas(&f.nota, miudo, largo));
    let sob_a_foto = q.foto.as_ref().map_or(0.0, |f| if f.palavras.is_empty() { 8.0 } else { 42.0 } + nota.len() as f32 * 16.0 + 12.0);
    let quer = q.foto.as_ref().map_or(0.0, |f| largo * desenho::medida(f.razao).0);
    let mut altura_da_foto = 0.0;
    let (mut dito, mut livre) = (Vec::new(), 0.0);
    for menos in [0.0, 2.0] {
        let (linhas, altura) = dizeres(t_, q, largo, menos);
        let sobra = fim - y - altura;
        let da_foto = (sobra - sob_a_foto).min(quer);
        let cabe = if q.foto.is_some() { da_foto >= 120f32.min(quer) } else { sobra >= 52.0 };
        (dito, livre) = (linhas, sobra);
        if cabe {
            altura_da_foto = da_foto;
            break;
        }
    }
    match &q.foto {
        Some(foto) if altura_da_foto >= 60.0 => y = a_foto(t_, foto, (x0, y, x1), altura_da_foto, &nota),
        _ if livre >= 52.0 => {
            if t_.figura(q.icone, x0, y + 20.0, (40.0, 40.0), 1.0) {
                y += 52.0;
            }
        }
        _ => {}
    }
    for (linha, alta, face, cor) in dito {
        let da_letra = face.px as f32 / t_.k * 4.0 / 3.0;
        if y + da_letra > fim + 4.0 {
            break;
        }
        t_.texto(x0, y + da_letra / 2.0, &linha, face, cor, false);
        y += alta;
    }
}

/// The comparison picture, its levels and what is said of it; where that ends.
fn a_foto(t_: &mut Tela, foto: &fotos::Foto, (x0, mut y, x1): (f32, f32, f32), alta: f32, nota: &[String]) -> f32 {
    let (k, largo) = (t_.k, x1 - x0);
    // (As wide as it is high for, in the middle of the column where the words left it less than its height.)
    let razao = desenho::medida(foto.razao).0;
    let inteira = (alta / razao).min(largo);
    let em = x0 + (largo - inteira) / 2.0;
    let (fw, fh) = ((inteira * k).round() as u32, (alta * k).round() as u32);
    let caixa = (em, y, em + inteira, y + alta);
    match fotos::pronta(foto, (fw, fh)) {
        Some(pixels) => t_.c.quadro(&pixels, (fw, fh), ((em * k).round() as u32, (y * k).round() as u32), 8.0 * k),
        // (On its way from the disk.)
        None => t_.placa(caixa, 8.0, CARTAO, 1.0),
    }
    t_.borda(caixa, 8.0, 1.0, CONTORNO, 1.0);
    y += alta + 8.0;
    if !foto.palavras.is_empty() {
        const ENTRE_NIVEIS: f32 = 4.0;
        let vaos = ENTRE_NIVEIS * (foto.palavras.len() - 1) as f32;
        let mut face = t_.face(14.0);
        let mut largas: Vec<f32> = Vec::new();
        for tamanho in [14.0, 13.0, 12.0, 11.0, 10.0] {
            face = t_.face(tamanho);
            largas = foto.palavras.iter().map(|p| t_.largura(p, face) + 11.0).collect();
            if largas.iter().sum::<f32>() + vaos <= largo {
                break;
            }
        }
        let sobra = (largo - vaos - largas.iter().sum::<f32>()) / largas.len() as f32;
        let mut x = x0;
        for (n, (palavra, usa)) in foto.palavras.iter().zip(&largas).enumerate() {
            let caixa = (x, y, x + usa + sobra, y + 30.0);
            let esta = n == foto.at;
            match (esta, foto.sabida) {
                (true, true) => {
                    t_.placa(caixa, 7.0, AMBAR, 0.22);
                    t_.borda(caixa, 7.0, 1.5, AMBAR, 1.0);
                }
                (true, false) => {
                    t_.placa(caixa, 7.0, PLACA, 0.7);
                    t_.borda(caixa, 7.0, 1.5, TEXTO_2, 1.0);
                }
                (false, _) => t_.placa(caixa, 7.0, PLACA, 0.7),
            }
            t_.no_meio(caixa, palavra, face, if esta { TEXTO } else { TEXTO_2 });
            x += usa + sobra + ENTRE_NIVEIS;
        }
        y += 34.0;
    }
    let miudo = t_.face(12.0);
    for linha in nota {
        t_.texto(x0, y + 8.0, linha, miudo, mix(PLACA, TEXTO_2, 0.85), false);
        y += 16.0;
    }
    y + 12.0
}

/// The keys at the foot. (The search's is a place to click too.)
fn rodape(t_: &mut Tela, q: &Quadro, onde: &Lugares, hits: &mut Hits) {
    let (x0, _, x1, y1) = onde.dentro;
    let meio = y1 - 11.0;
    // How much a hint's keys take, without painting them: as `Tela::botoes` does.
    let das_teclas = |t_: &mut Tela, nome: &str| -> f32 {
        let Some((_, xbox, ps, teclado)) = BOTOES.iter().find(|b| b.0 == nome) else { return 0.0 };
        let figuras = if q.com == 2 { ps } else { xbox };
        if q.com > 0 && !figuras.is_empty() && arte::figura(figuras[0], 18).is_some() {
            return figuras.len() as f32 * 24.0;
        }
        let face = t_.face(12.0);
        let mut uma = |tecla: &str| 6.0 + (t_.largura(tecla, face) + 10.0).max(18.0);
        if nome == "menu" && !q.abre.is_empty() { uma(&q.abre) } else { teclado.iter().map(|tecla| uma(tecla)).sum() }
    };
    let teclas: Vec<f32> = q.dicas.iter().map(|(nome, _)| das_teclas(t_, nome)).collect();
    let mut face = t_.face(13.0);
    let mut largas: Vec<f32> = Vec::new();
    for (tamanho, vao) in [(13.0, 12.0), (12.0, 8.0), (11.0, 6.0), (10.0, 4.0)] {
        face = t_.face(tamanho);
        largas = q.dicas.iter().zip(&teclas).map(|((_, dica), tecla)| tecla + t_.largura(dica, face) + vao).collect();
        if x0 + largas.iter().sum::<f32>() <= x1 + vao {
            break;
        }
    }
    // (Where not even the smallest letters fit, the last ones stay: how to close it is one.)
    let mut livre = x1 - x0 + 12.0;
    let mut cabem: Vec<usize> = Vec::new();
    for n in (0..largas.len()).rev().take(2).chain(0..largas.len().saturating_sub(2)) {
        if largas[n] <= livre {
            livre -= largas[n];
            cabem.push(n);
        }
    }
    cabem.sort_unstable();
    let mut x = x0;
    for n in cabem {
        let (nome, dica) = &q.dicas[n];
        let usa = t_.botoes(x, meio, nome, q);
        let caixa = (x, meio - 11.0, x + largas[n], meio + 11.0);
        t_.texto(x + usa, meio, dica, face, TEXTO_2, false);
        if *nome == "busca" && q.v.search.is_none() {
            hits.shortcuts.push((Hit::Search, t_.lugar(caixa)));
        }
        x += largas[n];
    }
}

/// The values of the row picked, over the list.
fn escolha(t_: &mut Tela, q: &Quadro, agora: usize, onde: &Lugares, escolhida: Option<Caixa>, hits: &mut Hits) {
    const CABECA: f32 = 56.0;
    const ALTA: f32 = 40.0;
    const AR: f32 = 24.0;
    let total = q.v.values.len();
    if total == 0 {
        return;
    }
    let lista = onde.lista;
    let linha = escolhida.unwrap_or((lista.0, lista.1, lista.2 - 12.0, lista.1 + LINHA));
    // (Between the groups and the keys, whatever the size.)
    let (de, ate) = (lista.1 - 16.0, lista.3 + 16.0);
    let cabem = total.min(VALORES).min((((ate - de) - CABECA - AR) / ALTA).max(1.0) as usize);
    let topo = agora.saturating_sub(cabem / 2).min(total - cabem);
    let alto = CABECA + cabem as f32 * ALTA + AR;
    let largo = (lista.2 - lista.0 - 24.0).min(464.0);
    let (x1, x0) = (linha.2, linha.2 - largo);
    let da_esta = CABECA + AR / 2.0 + (agora - topo) as f32 * ALTA + ALTA / 2.0;
    let y0 = ((linha.1 + linha.3) / 2.0 - da_esta).min(ate - alto).max(de);
    let caixa = (x0, y0, x1, y0 + alto);
    t_.placa((x0 - 2.0, y0 + 4.0, x1 + 2.0, y0 + alto + 8.0), 14.0, (0, 0, 0), 0.27);
    t_.placa(caixa, 12.0, PLACA, 0.97);
    t_.borda(caixa, 12.0, 1.5, CONTORNO, 1.0);
    let face = t_.encolhe(&q.v.about_title, &[15.0, 14.0, 13.0], largo - 32.0);
    t_.cabe(x0 + 16.0, y0 + 28.0, &q.v.about_title, face, AMBAR, false, largo - 32.0);
    t_.placa((x0 + 12.0, y0 + CABECA, x1 - 12.0, y0 + CABECA + 1.0), 0.0, CONTORNO, 0.8);
    let rola = total > cabem;
    let primeiro = y0 + CABECA + AR / 2.0;
    for (n, (nome, este)) in q.v.values.iter().enumerate().skip(topo).take(cabem) {
        let y = primeiro + (n - topo) as f32 * ALTA;
        let linha = (x0 + 8.0, y, x1 - if rola { 28.0 } else { 8.0 }, y + ALTA);
        let em = n == agora;
        if *este {
            t_.placa(linha, 8.0, AMBAR, if em { 0.22 } else { 0.16 });
            t_.figura("ic-ok", x0 + 16.0, y + ALTA / 2.0, (16.0, 16.0), 1.0);
        }
        let face = t_.encolhe(nome, &[16.0, 15.0, 14.0, 13.0], linha.2 - x0 - 48.0);
        t_.cabe(x0 + 40.0, y + ALTA / 2.0, nome, face, TEXTO, false, linha.2 - x0 - 48.0);
        if em {
            t_.anel(linha, 8.0);
        }
        hits.entries.push((n, t_.lugar(linha)));
    }
    if rola {
        t_.rolagem((x1 - 18.0, primeiro, x1 - 10.0, primeiro + cabem as f32 * ALTA), topo as f32 / (total - cabem) as f32, cabem as f32 / total as f32);
    }
    hits.menu = Some(t_.lugar(caixa));
}

/// A question over the box: its text and its two answers.
fn pergunta(t_: &mut Tela, q: &Quadro, menu: Caixa, hits: &mut Hits) {
    let Some(p) = &q.v.question else { return };
    let largo = 580f32.min(menu.2 - menu.0 - 48.0);
    let dentro = largo - 56.0;
    let face = t_.face(15.0);
    let texto = t_.em_linhas(&p.text, face, dentro);
    let alto = 158.0 + texto.len() as f32 * 21.0;
    let (cx, cy) = ((menu.0 + menu.2) / 2.0, (menu.1 + menu.3) / 2.0);
    let (x0, y0, x1, y1) = (cx - largo / 2.0, cy - alto / 2.0, cx + largo / 2.0, cy + alto / 2.0);
    t_.placa(menu, 14.0, (0, 0, 0), 0.35);
    t_.placa((x0 - 2.0, y0 + 4.0, x1 + 2.0, y1 + 8.0), 14.0, (0, 0, 0), 0.27);
    t_.placa((x0, y0, x1, y1), 12.0, PLACA, 0.98);
    t_.borda((x0, y0, x1, y1), 12.0, 1.5, CONTORNO, 1.0);
    let do_titulo = t_.encolhe(&p.title, &[20.0, 18.0, 16.0, 14.0], dentro);
    t_.cabe(x0 + 28.0, y0 + 36.0, &p.title, do_titulo, AMBAR, false, dentro);
    for (n, parte) in texto.iter().enumerate() {
        t_.texto(x0 + 28.0, y0 + 72.0 + n as f32 * 21.0, parte, face, TEXTO_2, false);
    }
    let cada = (dentro - 16.0) / 2.0;
    for (sim, texto, tecla, x) in [(true, t("look.reset.yes"), "a", x0 + 28.0), (false, t("look.reset.no"), "b", x0 + 44.0 + cada)] {
        let caixa = (x, y1 - 64.0, x + cada, y1 - 22.0);
        t_.placa(caixa, 10.0, if sim { AMBAR } else { TEXTO }, if sim { 1.0 } else { 0.06 });
        if sim {
            t_.anel(caixa, 10.0);
        }
        let mut face = t_.encolhe(texto, &[16.0, 15.0, 14.0, 13.0], cada - 80.0);
        // (Dark letters on light look thinner than they are.)
        if sim {
            (face.name, face.bold) = (crate::panels::f1::overlay::dfont::FAVELA, true);
        }
        let meio = (caixa.1 + caixa.3) / 2.0;
        // (The keys are light on dark: beside the word that is dark on light they are not.)
        let usada = if sim { 0.0 } else { t_.botoes(x + 12.0, meio, tecla, q) + 4.0 };
        t_.no_meio((x + 12.0 + usada, caixa.1, caixa.2 - 12.0, caixa.3), texto, face, if sim { ESCURO } else { TEXTO });
        hits.answers.push((sim, t_.lugar(caixa)));
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn the_list_stays_while_the_row_is_there_and_goes_two_lines_on() {
        // A heading and nineteen rows, in room for the heading and five of them.
        let altas: Vec<f32> = std::iter::once(alta(Some("t"))).chain(std::iter::repeat_n(alta(None), 19)).collect();
        let espaco = TITULO + VAO + 5.0 * LINHA + 4.0 * VAO;
        let em = |ficou, n| topo(&altas, espaco, ficou, Some(n)).0;
        let mais = topo(&altas, espaco, None, None).1;
        assert_eq!(mais, 15);
        assert_eq!((em(None, 1), em(Some((0, false)), 5)), (0, 0), "all there");
        // Below: it is seen, with the two after it.
        assert_eq!(em(Some((0, false)), 6), 4);
        assert_eq!(em(Some((4, false)), 5), 4, "and there it stays");
        // Above: with the two before it.
        assert_eq!((em(Some((10, false)), 9), em(Some((3, false)), 1)), (7, 0));
        assert_eq!(em(Some((0, false)), 19), mais);
        // The wheel's place is kept, whatever is picked; and it never goes past the end.
        assert_eq!((em(Some((9, true)), 1), em(Some((99, true)), 1)), (9, mais));
        // The row picked is always whole.
        for n in 1..20 {
            for ficou in 0..20 {
                let de = em(Some((ficou, false)), n);
                assert!(de <= n && altas[de..=n].iter().sum::<f32>() - VAO <= espaco + 0.5, "{n} {ficou} {de}");
            }
        }
        // A list that fits, one of nothing, and a heading without a name.
        assert_eq!(topo(&altas[..4], espaco, Some((3, true)), Some(1)), (0, 0));
        assert_eq!(topo(&[], espaco, None, None), (0, 0));
        assert_eq!(alta(Some("")), 0.0);
    }

    #[test]
    fn every_hint_has_its_keys() {
        for nome in ["dpad", "lados", "a", "b", "x", "y", "atalho", "favorito", "aba", "grupo", "busca", "menu"] {
            assert!(BOTOES.iter().filter(|b| b.0 == nome && !b.3.is_empty()).count() == 1, "{nome}");
        }
    }
}
