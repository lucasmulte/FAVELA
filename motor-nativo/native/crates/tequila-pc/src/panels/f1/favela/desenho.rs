//! The player's pad, or keyboard and mouse, drawn beside the menu while a row of a button or of a control's keys is picked: the button it is about is
//! lit, with what it does under it. The drawings are our own, the very files the launcher's "Meu controle" has, in `controle` of the menu's folder
//! of art (`LARP_CONTROLE_ART` names another): for each model `base.png`, `acesa/PART.png` (that part lit) and `pecas.json` (where each part is).
//! Without them the menu is as it was. (From FAVELA's older engine, `larp-gpu` `menu/desenho.rs` and `larp-hle` `settings/menu/desenho.rs`,
//! GPL-3.0-or-later; `LARP_F10_DESENHO=0` for none.)
use super::super::*;
use super::fotos::{Foto, Pixels, Tamanho};
use super::{Nosso, arte, fora, troca};
use crate::funcoes::json::{self, Value};
use crate::panels::f1::base::core::i18n;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use tequila_input::{favela_chord, mnk};

/// What these pictures' names begin with, among the comparison pictures' ([`super::fotos`] reads both).
pub(super) const DAQUI: &str = "controle/";
/// The highest a drawing is for the room's width: a higher one, the mouse, is made narrower.
const MAIS_ALTO: f32 = 0.72;

/// Where a part is, in parts of its drawing.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Lugar {
    /// Its lit picture's place, and its own: x, y, width, height.
    pub(super) imagem: [f32; 4],
    pub(super) area: Option<[f32; 4]>,
    /// Where the line of its label touches it, and the bend before that, where there is one.
    pub(super) ancora: Option<[f32; 2]>,
    pub(super) dobra: Option<[f32; 2]>,
    /// The side its label is at, and how high there.
    pub(super) esquerda: Option<bool>,
    pub(super) y: f32,
}

/// A drawing's measures: its height over its width, and where its parts are.
#[derive(Debug, Clone, PartialEq)]
struct Modelo {
    razao: f32,
    pecas: HashMap<String, Lugar>,
}

fn pasta() -> Option<PathBuf> {
    let dita = std::env::var_os("LARP_CONTROLE_ART").filter(|v| !v.is_empty()).map(PathBuf::from);
    dita.or_else(|| Some(arte::pasta()?.join("controle")))
}

fn numero(v: &Value, chave: &str) -> Option<f32> {
    v.get(chave)?.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
}

fn do_texto(texto: &str) -> Option<Modelo> {
    let tudo = json::parse(texto.trim_start_matches('\u{feff}'))?;
    let (largura, altura) = (numero(&tudo, "largura")?, numero(&tudo, "altura")?);
    let Value::Obj(pecas) = tudo.get("pecas")? else { return None };
    fn numeros<const N: usize>(v: Option<&Value>) -> Option<[f32; N]> {
        let Value::Arr(todos) = v? else { return None };
        let todos: Vec<f32> = todos.iter().filter_map(Value::as_f64).map(|n| n as f32).filter(|n| n.is_finite()).collect();
        todos.try_into().ok()
    }
    let onde = |p: &Value| -> Option<Lugar> {
        let cheia = |[_, _, w, h]: &[f32; 4]| *w > 0.0 && *h > 0.0;
        Some(Lugar {
            imagem: numeros(p.get("imagem")).filter(cheia)?,
            area: numeros(p.get("area")).filter(cheia),
            ancora: numeros(p.get("ancora")),
            dobra: numeros(p.get("dobra")),
            esquerda: p.get("lado").and_then(Value::as_str).map(|lado| lado == "E"),
            y: numero(p, "rotulo_y").unwrap_or(0.0),
        })
    };
    // (A part's name is also its picture's file.)
    let bom = |nome: &str| nome.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let pecas = pecas.iter().filter(|(nome, _)| bom(nome)).map(|(nome, p)| Some((nome.clone(), onde(p)?))).collect::<Option<HashMap<_, _>>>()?;
    (largura > 0.0 && altura > 0.0 && !pecas.is_empty()).then(|| Modelo { razao: altura / largura, pecas })
}

/// The drawing of that name, read once.
fn modelo(nome: &str) -> Option<Arc<Modelo>> {
    static LIDOS: LazyLock<Mutex<HashMap<String, Option<Arc<Modelo>>>>> = LazyLock::new(Mutex::default);
    let mut lidos = LIDOS.lock().unwrap_or_else(PoisonError::into_inner);
    lidos
        .entry(nome.to_owned())
        .or_insert_with(|| {
            let pasta = pasta()?.join(nome);
            let lido = std::fs::read_to_string(pasta.join("pecas.json")).ok().filter(|_| pasta.join("base.png").is_file()).and_then(|t| do_texto(&t));
            if lido.is_none() {
                tracing::info!("menu: there is no drawing `{nome}`");
            }
            lido.map(Arc::new)
        })
        .clone()
}

// ---------------------------------------------------------------- what is shown

/// The pad's parts, by the keys of [`bindings::BUTTONS`].
const DO_CONTROLE: [(&str, &str); 24] = [
    ("a", "A"),
    ("b", "B"),
    ("x", "X"),
    ("y", "Y"),
    ("lb", "LB"),
    ("rb", "RB"),
    ("lt", "LT"),
    ("rt", "RT"),
    ("ls", "LS"),
    ("rs", "RS"),
    ("view", "View"),
    ("menu", "Menu"),
    ("up", "DpadUp"),
    ("down", "DpadDown"),
    ("left", "DpadLeft"),
    ("right", "DpadRight"),
    ("create", "View"),
    ("touchpad", "Touchpad"),
    ("guide", "Guide"),
    ("misc", "Mute"),
    ("paddle_r1", "RP1"),
    ("paddle_l1", "LP1"),
    ("paddle_r2", "RP2"),
    ("paddle_l2", "LP2"),
];

pub(super) fn peca_do_controle(chave: &str) -> Option<&'static str> {
    DO_CONTROLE.iter().find(|(c, _)| *c == chave).map(|(_, p)| *p)
}

/// The key a part of a keyboard's or a mouse's drawing is.
fn tecla_da_peca(peca: &str) -> Option<u8> {
    Some(match peca {
        "Cedilha" => 0xBA,
        "Agudo" => 0xDB,
        "Til" => 0xDE,
        "ABNT_C1" => 0xC1,
        "ABNT_C2" => 0xC2,
        "Plus" => 0xBB,
        "Minus" => 0xBD,
        "Comma" => 0xBC,
        "Period" => 0xBE,
        "NumpadStar" => 0x6A,
        "NumpadPlus" => 0x6B,
        "NumpadMinus" => 0x6D,
        "NumpadDot" => 0x6E,
        "NumpadSlash" => 0x6F,
        _ => match peca.strip_prefix("Numpad").and_then(|n| n.parse::<u8>().ok()) {
            Some(n) if n < 10 => 0x60 + n,
            _ => return mnk::key_of(peca),
        },
    })
}

/// Whether a part is the key: the plain Shift, Ctrl and Alt are the ones of either side.
fn e_a_tecla(peca: u8, tecla: u8) -> bool {
    peca == tecla || matches!((tecla, peca), (0x10, 0xA0 | 0xA1) | (0x11, 0xA2 | 0xA3) | (0x12, 0xA4 | 0xA5))
}

/// Whether Windows' keyboard is the Brazilian ABNT2 one.
fn abnt2() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayoutNameW;
    let mut nome = [0u16; 9];
    // SAFETY: room for the eight digits and the end, as it asks.
    unsafe { GetKeyboardLayoutNameW(nome.as_mut_ptr()) != 0 && String::from_utf16_lossy(&nome[..8]) == "00010416" }
}

/// What a button (by the file's name of it, in small letters) does in a `lugar` of the game, as far as that has a name.
pub(super) fn faz_no_jogo(lugar: &str, peca: &str) -> Option<&'static str> {
    // (What pauses on foot pauses everywhere.)
    i18n::lookup(&format!("my_pad.a.{lugar}.{peca}")).or_else(|| if peca == "menu" { i18n::lookup("my_pad.a.foot.menu") } else { None })
}

/// A drawing with these parts lit; none: it is not there.
fn desenho(nomes: &[&str], pecas: &[&str], titulo: String, nota: String) -> Option<Foto> {
    // (The first that has all the parts, else the first there is.)
    let ha: Vec<(&str, Arc<Modelo>)> = nomes.iter().filter_map(|n| Some((*n, modelo(n)?))).collect();
    let (nome, modelo) = ha.iter().find(|(_, m)| pecas.iter().all(|p| m.pecas.contains_key(*p))).or(ha.first())?;
    let acesas: Vec<&str> = pecas.iter().copied().filter(|p| modelo.pecas.contains_key(*p)).collect();
    Some(Foto { arquivos: vec![format!("{DAQUI}{nome}|{}", acesas.join("+"))], palavras: Vec::new(), at: 0, sabida: true, nota, titulo, razao: modelo.razao })
}

fn controle(pecas: &[&str], titulo: String, nota: String) -> Option<Foto> {
    let ps = crate::panels::f1::base::modules::gameinput::playstation_pad_present();
    let nomes: &[&str] = if ps { &["dualsense", "dualsense-edge", "ds4"] } else { &["xbox", "xbox-elite", "padrao"] };
    // (The button beside the menu's is Share there.)
    let pecas: Vec<&str> = pecas.iter().map(|p| if *p == "Mute" && !ps { "Share" } else { *p }).collect();
    desenho(nomes, &pecas, titulo, nota)
}

/// What the picked row is about, if it is a button or a key.
pub(super) fn da_linha(item: Item) -> Option<Foto> {
    static ON: LazyLock<bool> = LazyLock::new(|| std::env::var("LARP_F10_DESENHO").map_or(true, |v| v.trim() != "0"));
    if !*ON {
        return None;
    }
    match item {
        Item::PadFind => controle(&[], i18n::text("look.padbind.find.label").to_owned(), String::new()),
        Item::PadBind(i) => {
            let faz = bindings::binding(i);
            let chave = match faz {
                Action::Title => Some(bindings::BUTTONS[i].key),
                Action::Pad(bit) => bindings::BUTTONS.iter().find(|b| b.bit == bit).map(|b| b.key),
                _ => None,
            };
            let mut nota = if faz == Action::Title { Vec::new() } else { vec![format!("{}.", pad_action_name(faz).trim_end_matches('.'))] };
            if let Some(peca) = chave.and_then(peca_do_controle) {
                nota.extend(troca::em_cada_lugar(peca));
            }
            let peca = peca_do_controle(bindings::BUTTONS[i].key);
            controle(&peca.into_iter().collect::<Vec<_>>(), pad_button_name(i), nota.join(" "))
        }
        Item::Favela(nosso @ (Nosso::Combinacao | Nosso::Tempo | Nosso::Gravar)) => {
            let bits = favela_chord::chord();
            let pecas: Vec<&str> = bindings::BUTTONS.iter().filter(|b| b.bit & bits != 0).filter_map(|b| peca_do_controle(b.key)).collect();
            controle(&pecas, super::acoes::rotulo(nosso), String::new())
        }
        Item::Bind(i) => {
            let teclas: Vec<u8> = mouse::format_binding(mouse::CONTROLS[i].key).split(',').filter_map(|n| mnk::key_of(n.trim())).collect();
            let teclado = if abnt2() { ["teclado-abnt2", "teclado-us"] } else { ["teclado-us", "teclado-abnt2"] };
            let do_mouse = ["mouse"];
            // (The mouse where the first of its keys is one of the mouse's.)
            let no_mouse = teclas.first().is_some_and(|k| acende(&do_mouse, &[*k]).is_some_and(|p| !p.is_empty()));
            let nomes: &[&str] = if no_mouse { &do_mouse } else { &teclado };
            let pecas = acende(nomes, &teclas)?;
            let pecas: Vec<&str> = pecas.iter().map(String::as_str).collect();
            desenho(nomes, &pecas, i18n::text(&format!("look.bind.{}", mouse::CONTROLS[i].key)).to_owned(), binding_shown(i))
        }
        _ => None,
    }
}

/// The parts of the first drawing there is that are one of the keys, always in the same order.
fn acende(nomes: &[&str], teclas: &[u8]) -> Option<Vec<String>> {
    let modelo = nomes.iter().find_map(|n| modelo(n))?;
    let sao = |peca: &&String| tecla_da_peca(peca).is_some_and(|p| teclas.iter().any(|t| e_a_tecla(p, *t)));
    let mut pecas: Vec<String> = modelo.pecas.keys().filter(sao).cloned().collect();
    pecas.sort_unstable();
    Some(pecas)
}

// ---------------------------------------------------------------- "Meu controle"

/// The tab with the drawing over its rows.
pub(super) const ABA: &str = "menu.tab.my_pad";
/// The pads that are drawn, by their folders, with the texts that name them.
const MODELOS: [(&str, &str); 6] = [
    ("xbox", "my_pad.model.xbox"),
    ("xbox-elite", "my_pad.model.xbox_elite"),
    ("dualsense", "my_pad.model.dualsense"),
    ("dualsense-edge", "my_pad.model.dualsense_edge"),
    ("ds4", "my_pad.model.ds4"),
    ("padrao", "my_pad.model.padrao"),
];
pub(super) const LUGARES: [&str; 3] = ["foot", "car", "aircraft"];
/// The pad the player wants to see (none: the one that is plugged in), and what of the game the labels are about.
static QUAL: AtomicUsize = AtomicUsize::new(usize::MAX);
static ONDE: AtomicUsize = AtomicUsize::new(0);

/// The drawings that are there, by their places in [`MODELOS`].
fn os_que_ha() -> Vec<usize> {
    (0..MODELOS.len()).filter(|n| modelo(MODELOS[*n].0).is_some()).collect()
}

/// Which of them is seen, and which one would be if the player had not chosen.
fn o_visto(ha: &[usize]) -> Option<(usize, usize)> {
    let nome = if crate::panels::f1::base::modules::gameinput::playstation_pad_present() { "dualsense" } else { "xbox" };
    let ligado = ha.iter().position(|n| MODELOS[*n].0 == nome).unwrap_or(0);
    let quer = QUAL.load(Relaxed);
    (!ha.is_empty()).then(|| (ha.iter().position(|n| *n == quer).unwrap_or(ligado), ligado))
}

/// What of the game the drawing and the rows under it are about, by its place in [`LUGARES`].
pub(super) fn lugar() -> usize {
    ONDE.load(Relaxed).min(LUGARES.len() - 1)
}

/// The drawing seen.
fn a_vista() -> Option<&'static str> {
    let ha = os_que_ha();
    Some(MODELOS[ha[o_visto(&ha)?.0]].0)
}

/// Whether it is one of Sony's, and the one with buttons on its back. (No drawing: the pad that is plugged in.)
fn marcas(nome: Option<&str>) -> (bool, bool) {
    let ps = nome.map_or_else(crate::panels::f1::base::modules::gameinput::playstation_pad_present, |n| matches!(n, "dualsense" | "dualsense-edge" | "ds4"));
    (ps, nome == Some("dualsense-edge"))
}

/// The parts of the drawing seen; none: there is none.
pub(super) fn pecas_que_ha() -> Option<Vec<String>> {
    Some(modelo(a_vista()?)?.pecas.keys().cloned().collect())
}

/// What is printed on that part of the pad seen.
pub(super) fn nome_da_peca(peca: &str) -> Option<String> {
    let (ps, edge) = marcas(a_vista());
    DO_CONTROLE.iter().filter(|(_, p)| *p == peca).find_map(|(chave, _)| no_botao(chave, ps, edge))
}

/// The tab's first two rows: which pad is drawn, and whether its labels say what the buttons do on foot, driving or flying.
pub(super) struct DoDesenho;

impl fora::Parte for DoDesenho {
    fn linhas(&self) -> Vec<fora::Linha> {
        let ha = os_que_ha();
        let Some((agora, ligado)) = o_visto(&ha) else { return Vec::new() };
        let texto = |chave: &str| i18n::text(chave).to_owned();
        let linha = |chave: &str, sobre: &str, valores: Vec<String>, agora: usize, padrao: usize| fora::Linha {
            chave: chave.to_owned(),
            aba: ABA,
            secao: ABA,
            rotulo: texto(chave),
            sobre: texto(sobre),
            valores,
            agora,
            padrao: Some(padrao),
            faz: false,
        };
        vec![
            linha("my_pad.model", "my_pad.model.about", ha.iter().map(|n| texto(MODELOS[*n].1)).collect(), agora, ligado),
            linha("my_pad.seat", "my_pad.seat.edits", LUGARES.iter().map(|l| texto(&format!("my_pad.seat.{l}"))).collect(), ONDE.load(Relaxed), 0),
        ]
    }

    fn escolhe(&self, chave: &str, valor: Option<usize>) -> Option<String> {
        let valor = valor?;
        if chave == "my_pad.seat" {
            ONDE.store(valor.min(LUGARES.len() - 1), Relaxed);
        } else {
            QUAL.store(*os_que_ha().get(valor)?, Relaxed);
        }
        None
    }
}

/// A button of the drawing: its name on the pad and what it does, and where a click on it goes: the line of the list that is about it, or past them
/// ([`troca::DO_DESENHO`]).
pub(super) struct Parte {
    pub(super) peca: &'static str,
    pub(super) botao: String,
    pub(super) faz: String,
    pub(super) linha: usize,
    pub(super) acesa: bool,
    pub(super) escolhida: bool,
    pub(super) lugar: Lugar,
}

/// The pad as it is drawn over the rows of its tab.
pub(super) struct Grande {
    pub(super) nome: String,
    pub(super) razao: f32,
    pub(super) partes: Vec<Parte>,
}

/// What is printed on a button (the keys of [`bindings::BUTTONS`]). None: that pad has it by another key.
fn no_botao(chave: &str, ps: bool, edge: bool) -> Option<String> {
    let (xbox, sony) = match chave {
        "a" => ("A", "\u{2715}"),
        "b" => ("B", "\u{25cb}"),
        "x" => ("X", "\u{25a1}"),
        "y" => ("Y", "\u{25b3}"),
        "lb" => ("LB", "L1"),
        "rb" => ("RB", "R1"),
        "lt" => ("LT", "L2"),
        "rt" => ("RT", "R2"),
        "ls" => ("LS", "L3"),
        "rs" => ("RS", "R3"),
        "view" => ("View", ""),
        "create" => ("", "Create"),
        "touchpad" => ("", "Touchpad"),
        "menu" => ("Menu", "Options"),
        "up" => ("\u{2191}", "\u{2191}"),
        "down" => ("\u{2193}", "\u{2193}"),
        "left" => ("\u{2190}", "\u{2190}"),
        "right" => ("\u{2192}", "\u{2192}"),
        "guide" => ("Guide", "PS"),
        "misc" => ("Share", if edge { "" } else { "Mute" }),
        "paddle_r1" => ("P1", "my_pad.back_right"),
        "paddle_l1" => ("P3", "my_pad.back_left"),
        "paddle_r2" => ("P2", "my_pad.fn_right"),
        "paddle_l2" => ("P4", "my_pad.fn_left"),
        _ => return None,
    };
    let nome = if ps { sony } else { xbox };
    (!nome.is_empty()).then(|| if nome.starts_with("my_pad.") { i18n::text(nome).to_owned() } else { nome.to_owned() })
}

/// The drawing for the rows of the tab (`linhas`: each with its line of the list), with the one picked lit.
pub(super) fn grande(linhas: &[(Item, usize)], picada: Option<Item>) -> Option<Grande> {
    let nome = a_vista()?;
    let modelo = modelo(nome)?;
    let (ps, edge) = marcas(Some(nome));
    let mapa = troca::do_desenho();
    let botao = |i: usize| no_botao(bindings::BUTTONS[i].key, ps, edge);
    let do_jogo = |i: usize| troca::da_peca(mapa.as_ref(), peca_do_controle(bindings::BUTTONS[i].key)?);
    let faz = |i: usize, nome: &str| match bindings::binding(i) {
        Action::Title => do_jogo(i).unwrap_or_else(|| i18n::format("my_pad.original", &[&nome])),
        outra @ Action::Pad(bit) => bindings::BUTTONS.iter().position(|b| b.bit == bit).and_then(do_jogo).unwrap_or_else(|| pad_action_name(outra)),
        outra => pad_action_name(outra),
    };
    let do_atalho = matches!(picada, Some(Item::Favela(Nosso::Combinacao | Nosso::Tempo | Nosso::Gravar)));
    let da_troca = match picada {
        Some(Item::Favela(Nosso::Troca(linha))) => troca::acesa(linha),
        _ => None,
    };
    let partes = linhas
        .iter()
        .filter_map(|&(item, linha)| {
            let Item::PadBind(i) = item else { return None };
            let (b, botao) = (&bindings::BUTTONS[i], botao(i)?);
            let peca = peca_do_controle(b.key).map(|p| if p == "Mute" && !ps { "Share" } else { p })?;
            let escolhida = picada == Some(item) || da_troca == Some(peca);
            // (A click on one that can be changed chooses it, on another it goes to its row.)
            let linha = troca::a_peca(peca).map_or(linha, |n| troca::DO_DESENHO + n);
            let acesa = escolhida || do_atalho && favela_chord::chord() & b.bit != 0;
            Some(Parte { peca, faz: faz(i, &botao), botao, linha, acesa, escolhida, lugar: modelo.pecas.get(peca)?.clone() })
        })
        .collect::<Vec<_>>();
    (!partes.is_empty()).then(|| Grande { nome: nome.to_owned(), razao: modelo.razao, partes })
}

/// A file of a drawing made `para` pixels (straight alpha; the mean of what each pixel covers). The last ones are kept.
pub(super) fn reduzida(nome: &str, arquivo: &str, para: Tamanho) -> Option<Arc<Vec<u8>>> {
    type Feita = ((String, Tamanho), Option<Arc<Vec<u8>>>);
    static FEITAS: Mutex<Vec<Feita>> = Mutex::new(Vec::new());
    const GUARDA: usize = 16;
    if para.0 == 0 || para.1 == 0 {
        return None;
    }
    let chave = (format!("{nome}/{arquivo}"), para);
    let mut feitas = FEITAS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(ja) = feitas.iter().find(|f| f.0 == chave) {
        return ja.1.clone();
    }
    let feita = pasta().and_then(|p| crate::achievements::picture_file(&p.join(nome).join(arquivo))).filter(|(w, h, t)| *w > 0 && *h > 0 && t.len() >= *w as usize * *h as usize * 4);
    let feita = feita.map(|(w, h, texels)| Arc::new(menor(&texels, (w, h), para)));
    if feitas.len() >= GUARDA {
        feitas.remove(0);
    }
    feitas.push((chave, feita.clone()));
    feita
}

/// `bgra` (straight alpha) of `de` made `para`.
fn menor(bgra: &[u8], de: Tamanho, para: Tamanho) -> Vec<u8> {
    let faixa = |at: u32, de: u32, para: u32| {
        let a = u64::from(at) * u64::from(de) / u64::from(para);
        let b = (u64::from(at + 1) * u64::from(de)).div_ceil(u64::from(para));
        a as usize..(b.max(a + 1) as usize).min(de as usize)
    };
    let mut saida = Vec::with_capacity(para.0 as usize * para.1 as usize * 4);
    for y in 0..para.1 {
        for x in 0..para.0 {
            let (linhas, colunas) = (faixa(y, de.1, para.1), faixa(x, de.0, para.0));
            let quantos = (linhas.len() * colunas.len()) as u32;
            let mut soma = [0u32; 4];
            for v in linhas {
                for t in bgra[(v * de.0 as usize + colunas.start) * 4..(v * de.0 as usize + colunas.end) * 4].chunks_exact(4) {
                    let a = u32::from(t[3]);
                    soma[3] += a;
                    for (s, c) in soma.iter_mut().zip([t[0], t[1], t[2]]) {
                        *s += u32::from(c) * a;
                    }
                }
            }
            let cobre = soma[3].max(1);
            saida.extend([soma[0] / cobre, soma[1] / cobre, soma[2] / cobre, soma[3] / quantos.max(1)].map(|v| v as u8));
        }
    }
    saida
}

// ---------------------------------------------------------------- the pixels

/// How high a drawing is for its width, and how wide it is of the room there is.
pub(super) fn medida(razao: f32) -> (f32, f32) {
    if razao > MAIS_ALTO { (MAIS_ALTO, MAIS_ALTO / razao) } else { (razao, 1.0) }
}

/// The picture `bgra` (straight alpha) of `de` over `saida`, at `em` (x, y, width, height, in parts of it): the mean of what each pixel covers.
fn por_cima(saida: &mut [[u8; 4]], (w, h): Tamanho, bgra: &[u8], de: Tamanho, em: [f32; 4]) {
    let [x0, y0, largo, alto] = [em[0] * w as f32, em[1] * h as f32, em[2] * w as f32, em[3] * h as f32];
    if largo < 1.0 || alto < 1.0 || bgra.len() < de.0 as usize * de.1 as usize * 4 {
        return;
    }
    // The pixels of the picture under a pixel here.
    let faixa = |at: u32, zero: f32, tamanho: f32, quantos: u32| {
        let a = ((at as f32 - zero) / tamanho * quantos as f32).max(0.0) as u32;
        let b = ((at as f32 + 1.0 - zero) / tamanho * quantos as f32).ceil().max(0.0) as u32;
        (a < quantos && b > 0).then(|| a as usize..b.max(a + 1).min(quantos) as usize)
    };
    for y in y0.max(0.0) as u32..((y0 + alto).ceil() as u32).min(h) {
        let Some(linhas) = faixa(y, y0, alto, de.1) else { continue };
        for x in x0.max(0.0) as u32..((x0 + largo).ceil() as u32).min(w) {
            let Some(colunas) = faixa(x, x0, largo, de.0) else { continue };
            let mut soma = [0u32; 4];
            for v in linhas.clone() {
                for u in colunas.clone() {
                    let p = &bgra[(v * de.0 as usize + u) * 4..][..4];
                    let a = u32::from(p[3]);
                    soma[3] += a;
                    for (s, c) in soma.iter_mut().zip([p[2], p[1], p[0]]) {
                        *s += u32::from(c) * a;
                    }
                }
            }
            let tudo = (linhas.len() * colunas.len()) as u32 * 255;
            let para = &mut saida[(y * w + x) as usize];
            for (c, s) in para.iter_mut().zip([soma[0], soma[1], soma[2]]) {
                *c = ((s + u32::from(*c) * (tudo - soma[3]) + tudo / 2) / tudo) as u8;
            }
        }
    }
}

/// The drawing a name of this module's says, `para` pixels, on the card's own colour.
pub(super) fn faz(nome: &str, para: Tamanho, (r, g, b): (u8, u8, u8)) -> Option<Pixels> {
    let (nome, acesas) = nome.strip_prefix(DAQUI)?.split_once('|')?;
    let (modelo, pasta) = (modelo(nome)?, pasta()?.join(nome));
    let (_, da_largura) = medida(modelo.razao);
    let mut saida = vec![[r, g, b, 0xff]; para.0 as usize * para.1 as usize];
    let sobra = (1.0 - da_largura) / 2.0;
    let (w, h, texels) = crate::achievements::picture_file(&pasta.join("base.png"))?;
    por_cima(&mut saida, para, &texels, (w, h), [sobra, 0.0, da_largura, 1.0]);
    for peca in acesas.split('+').filter(|p| !p.is_empty()) {
        let Some([x, y, lw, lh]) = modelo.pecas.get(peca).map(|l| l.imagem) else { continue };
        if let Some((w, h, texels)) = crate::achievements::picture_file(&pasta.join("acesa").join(format!("{peca}.png"))) {
            por_cima(&mut saida, para, &texels, (w, h), [sobra + x * da_largura, y, lw * da_largura, lh]);
        }
    }
    Some(Arc::new(saida))
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn a_drawings_measures_are_read_and_a_wrong_file_is_none() {
        let bom = r#"{"modelo":"xbox","largura":1500,"altura":1000,"pecas":{"A":{"centro":[0.7,0.5],"imagem":[0.7,0.4,0.1,0.2],"lado":"D"},"../x":{"imagem":[0,0,1,1]}}}"#;
        let m = do_texto(bom).unwrap();
        assert!((m.razao - 2.0 / 3.0).abs() < 1e-5 && m.pecas.len() == 1 && m.pecas["A"].imagem == [0.7, 0.4, 0.1, 0.2] && m.pecas["A"].esquerda == Some(false) && m.pecas["A"].ancora.is_none());
        for ruim in ["", "{", r#"{"largura":0,"altura":1,"pecas":{}}"#, r#"{"largura":1,"altura":1,"pecas":{"A":{"imagem":[1,2]}}}"#] {
            assert_eq!(do_texto(ruim), None, "{ruim}");
        }
        assert_eq!((medida(0.5), medida(1.44)), ((0.5, 1.0), (0.72, 0.5)));
    }

    #[test]
    fn a_picture_made_smaller_keeps_its_colour_at_the_edges() {
        // (A red pixel beside a clear one: half of it covers, and it is still red.)
        assert_eq!(menor(&[0, 0, 255, 255, 9, 9, 9, 0], (2, 1), (1, 1)), [0, 0, 255, 127]);
        assert_eq!(menor(&[1, 2, 3, 255], (1, 1), (2, 1)), [1, 2, 3, 255, 1, 2, 3, 255]);
    }

    #[test]
    fn each_pad_has_its_own_names_and_every_button_one_of_them() {
        for b in bindings::BUTTONS {
            assert!([(false, false), (true, false), (true, true)].iter().any(|(ps, edge)| no_botao(b.key, *ps, *edge).is_some()), "{}", b.key);
        }
        assert_eq!((no_botao("view", true, false), no_botao("create", false, false)), (None, None));
        assert_eq!(no_botao("lt", true, false).as_deref(), Some("L2"));
    }

    #[test]
    fn every_button_and_the_keys_have_their_part() {
        for b in bindings::BUTTONS {
            assert!(peca_do_controle(b.key).is_some(), "{}", b.key);
        }
        for (peca, tecla) in [("Numpad5", 0x65), ("NumpadDot", 0x6E), ("0x13", 0x13), ("Cedilha", 0xBA), ("W", b'W'), ("Mouse3", 4), ("Space", 32), ("F11", 0x7A), ("PgUp", 0x21)] {
            assert_eq!(tecla_da_peca(peca), Some(tecla), "{peca}");
        }
        assert!(e_a_tecla(0xA1, 0x10) && e_a_tecla(b'W', b'W') && !e_a_tecla(0xA1, 0x11) && !e_a_tecla(0x10, 0xA1));
    }

    #[test]
    fn a_lit_part_lies_over_the_drawing_where_it_belongs() {
        let mut saida = vec![[10, 20, 30, 255]; 16];
        // A white pixel, half covering, over the lower right quarter.
        por_cima(&mut saida, (4, 4), &[255, 255, 255, 128], (1, 1), [0.5, 0.5, 0.5, 0.5]);
        assert_eq!((saida[0], saida[5], saida[11][3]), ([10, 20, 30, 255], [10, 20, 30, 255], 255));
        assert!(saida[10][0] > 125 && saida[10][0] < 140 && saida[15] == saida[10]);
        // One larger than the place is its mean; what it does not cover stays.
        let dois = [[0u8, 0, 255, 255], [0, 0, 0, 0]].concat();
        por_cima(&mut saida, (4, 4), &dois, (2, 1), [0.0, 0.0, 0.25, 0.25]);
        assert_eq!(saida[0], [133, 10, 15, 255]);
    }
}
