//! The offscreen check of the menu's drawing (F10 art, item A; §7.1 of
//! `integ/F10-ARTE-CODEX-INTEGRAR.md`): the frames `look.rs` makes,
//! rasterised on the CPU as `draw.rs` has the card draw them (the same
//! clip, edge functions at the pixels' centres with the top-left rule,
//! colours with their alpha multiplied in, interpolated in display values,
//! bilinear samples clamped at the edge, `ONE`/`INV_SRC_ALPHA` blending)
//! over procedural scenes, and measured against Codex's numbers.
//!
//! No card and no title: only cargo goes through the queue. Pictures and
//! `relatorio.txt` go to `LARP_F10_RENDER_DIR` when it is set; the kit is
//! `LARP_F10_KIT` (else the launcher's), and without it the checks skip.
//! `f10_e_mini_rapido` runs with the menu's tests; `f10_render_completo`
//! (ignored) runs the whole matrix, in release.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{Color32, Rect, Vec2};

use super::layout::{CompactLayout, Fig, Laid, Layout, RowRects};
use super::look::{self, Art, Frame, colour};
use super::retrato::{Canvas, Cena, Pintor, Tex, cena, rasteriza, sample};
use super::{Compact, CompactHit, CompactLine, Dropdown, HintPart, Hit, Icon, Ladder, Line, Pic, Place, Screen, ScrollPart, Shown, Tab};
use crate::overlay::Tone;

/// How a screen is driven (§7.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Modo {
    /// A pad, the hints Xbox's.
    Controle,
    /// A DualSense.
    ControlePs,
    Teclado,
    MouseSobre,
    MousePressionado,
}

impl Modo {
    fn name(self) -> &'static str {
        match self {
            Modo::Controle => "controle",
            Modo::ControlePs => "dualsense",
            Modo::Teclado => "teclado",
            Modo::MouseSobre => "mouse-sobre",
            Modo::MousePressionado => "mouse-pressionado",
        }
    }
}

/// The hints of `modo` in pieces.
fn dicas(modo: Modo) -> Vec<HintPart> {
    let t = |s: &str| HintPart::Text(s.into());
    let b = HintPart::Button;
    let k = |s: &str| HintPart::Key(s.into());
    match modo {
        Modo::ControlePs => vec![b(Pic::PsCruz), t(" ligar    "), b(Pic::PsCirculo), t(" fechar    "), b(Pic::PsL1), t("/"), b(Pic::PsR1), t(" aba")],
        Modo::Teclado => vec![
            k("Enter"),
            t(" ligar    "),
            k("Esc"),
            t(" fechar    "),
            k("PgUp"),
            t("/"),
            k("PgDn"),
            t(" aba    "),
            k("Del"),
            t(" restaurar    "),
            k("Q"),
            t(" favorito"),
        ],
        _ => vec![b(Pic::PadA), t(" ligar    "), b(Pic::PadB), t(" fechar    "), b(Pic::PadLb), t("/"), b(Pic::PadRb), t(" aba")],
    }
}

fn linha(label: &str, value: &str) -> Line {
    Line { label: label.into(), value: value.into(), tone: Tone::Now, about: String::new(), ..Default::default() }
}

/// The F10 menu of §7.1: sixteen tabs with the new icons, thirty lines (it
/// rolls), a group's name with its picture, a pick without arrows in its
/// words, a long label, mods with their seals and risks, a number at its
/// last; the focus on the fourth line.
pub(super) fn tela_f10(modo: Modo) -> Screen {
    let tabs = [
        ("Mods", Icon::Mods),
        ("Mods extremos", Icon::Extreme),
        ("Online", Icon::Online),
        ("Rede", Icon::Rede),
        ("Controle", Icon::Controle),
        ("Teclado e mouse", Icon::KeyboardMouse),
        ("Mecânicas", Icon::Mechanics),
        ("NVIDIA e DLSS", Icon::Upscaling),
        ("Imagem", Icon::Image),
        ("Luz e sombras", Icon::Light),
        ("Geometria", Icon::Geometry),
        ("Texturas", Icon::Textures),
        ("Água e efeitos", Icon::Water),
        ("Ray tracing", Icon::RayTracing),
        ("Desempenho", Icon::Speed),
        ("Tela e FPS", Icon::Screen),
    ];
    let mut lines = vec![
        Line { header: true, lead: Some(Pic::GrupoVeiculo), ..linha("Veículo", "") },
        Line { badges: vec![Pic::SeloLigado], ..linha("Carro indestrutível", "ligado") },
        Line { badges: vec![Pic::SeloIndisponivel, Pic::RiscoExtremo], ..linha("Consertar o veículo", "fazer") },
        Line { about: "Escolhe o modelo que o próximo aperto gera.".into(), steps: true, ..linha("Veículo", "banshee") },
        Line { at_last: true, steps: true, ladder: Some(Ladder { steps: 4, at: Some(3), outlined: false }), ..linha("Gatilhos adaptativos do DualSense (força)", "100 %") },
        Line { lead: Some(Pic::CtlDualsense), badges: vec![Pic::CtlBluetooth, Pic::Bat75], ..linha("DualSense", "72 %") },
        linha("Trocar o carro", "rhino"),
    ];
    for n in lines.len()..30 {
        lines.push(if n == 12 {
            Line { header: true, lead: Some(Pic::GrupoJogador), ..linha("Jogador", "") }
        } else {
            linha(&format!("Opção {n}"), "desligado")
        });
    }
    Screen {
        title: "Ajustes no jogo".into(),
        tabs: tabs.map(|(name, icon)| Tab { name: name.into(), icon, marks: Vec::new() }).into(),
        tab: 0,
        lines,
        at: 3,
        note: None,
        hints: "↑↓ mover    ✕ ligar    ○ fechar".into(),
        hint_parts: dicas(modo),
        hover: (modo == Modo::MouseSobre).then_some(Hit::Row(7)),
        pressed: (modo == Modo::MousePressionado).then_some(Hit::StepRight(3)),
        ..Default::default()
    }
}

/// The forty vehicles of the dropdown, "banshee" the 13th.
fn veiculos() -> Vec<String> {
    (0..40).map(|n| if n == 12 { "banshee".to_owned() } else { format!("veículo {n:02}") }).collect()
}

/// The F10 menu with the vehicles' list open over a low line (`chosen` the
/// item the keys are on), the pointer over the 11th.
pub(super) fn tela_lista(chosen: usize) -> Screen {
    let mut s = tela_f10(Modo::MousePressionado);
    s.at = 24;
    s.lines[24] = Line { steps: true, ..linha("Veículo", "banshee") };
    s.pressed = None;
    s.hover = Some(Hit::List(10));
    s.dropdown = Some(Dropdown { items: veiculos(), chosen, first: 8, prefix: "ba".into() });
    s
}

/// The small window of §7.1: forty lines, groups with their pictures, the
/// search with its magnifier, seals and a risk, a long label.
pub(super) fn mini(modo: Modo, scale: f32, opacity: f32, place: Place) -> Compact {
    let l = |label: &str, value: &str| CompactLine { label: label.into(), value: value.into(), tone: Tone::Now, ..Default::default() };
    let mut lines = vec![
        CompactLine { header: true, lead: Some(Pic::GrupoFavoritos), ..l("Favoritos", "") },
        CompactLine { badges: vec![Pic::SeloLigado], ..l("Carro indestrutível", "ligado") },
        CompactLine { badges: vec![Pic::SeloIndisponivel, Pic::RiscoExtremo], ..l("Pneus à prova de bala em todos os carros próximos", "desligado") },
        CompactLine { steps: true, ..l("Veículo", "banshee") },
        CompactLine { header: true, lead: Some(Pic::GrupoVeiculo), ..l("Veículo", "") },
    ];
    for n in lines.len()..40 {
        lines.push(l(&format!("Mod {n}"), "desligado"));
    }
    let footer_parts = match modo {
        Modo::Teclado => vec![HintPart::Key("Esc".into()), HintPart::Text(" volta    ".into()), HintPart::Key("Enter".into()), HintPart::Text(" liga".into())],
        Modo::ControlePs => vec![HintPart::Button(Pic::PsCirculo), HintPart::Text(" volta    ".into()), HintPart::Button(Pic::PsCruz), HintPart::Text(" liga".into())],
        _ => vec![HintPart::Button(Pic::PadB), HintPart::Text(" volta    ".into()), HintPart::Button(Pic::PadA), HintPart::Text(" liga".into())],
    };
    Compact {
        title: "FAVELA · Mods".into(),
        search: "car".into(),
        count: "7 / 59".into(),
        lines,
        at: 3,
        right: true,
        focused: true,
        footer: "F4 fecha · Esc volta ao jogo".into(),
        status: Some(("✓ Carro indestrutível: ligado".into(), Tone::Now)),
        scale,
        opacity,
        place,
        footer_parts,
        hover: (modo == Modo::MouseSobre).then_some(CompactHit::Row(6)),
        pressed: (modo == Modo::MousePressionado).then_some(CompactHit::StepRight(3)),
        dropdown: (modo == Modo::MousePressionado).then(|| Dropdown { items: veiculos(), chosen: 12, first: 8, prefix: "ba".into() }),
        ..Default::default()
    }
}

/// The measures taken, one line each: `caso;medida;esperado;medido;ok`.
#[derive(Default)]
pub(super) struct Relatorio {
    linhas: Vec<String>,
    falhas: Vec<String>,
}

impl Relatorio {
    fn mede(&mut self, caso: &str, medida: &str, esperado: impl std::fmt::Display, medido: impl std::fmt::Display, ok: bool) {
        let line = format!("{caso};{medida};{esperado};{medido};{}", if ok { "ok" } else { "FALHOU" });
        if !ok {
            self.falhas.push(line.clone());
        }
        self.linhas.push(line);
    }

    fn termina(self, out: Option<&Path>) {
        if let Some(dir) = out {
            let mut all = String::from("caso;medida;esperado;medido;ok\n");
            for l in &self.linhas {
                all.push_str(l);
                all.push('\n');
            }
            std::fs::write(dir.join("relatorio.txt"), all).unwrap();
        }
        assert!(self.falhas.is_empty(), "{} of {} measures failed:\n{}", self.falhas.len(), self.linhas.len(), self.falhas.join("\n"));
    }
}

/// A rectangle of points in whole pixels at `s` pixels a point (all it touches).
fn px(r: Rect, s: f32) -> (i64, i64, i64, i64) {
    ((r.min.x * s).floor() as i64, (r.min.y * s).floor() as i64, (r.max.x * s).ceil() as i64, (r.max.y * s).ceil() as i64)
}

fn far(a: [u8; 3], b: Color32) -> u8 {
    (0..3).map(|k| a[k].abs_diff(b.to_array()[k])).max().unwrap_or(0)
}

fn rgb(c: Color32) -> [f32; 3] {
    let [r, g, b, _] = c.to_array();
    [f32::from(r), f32::from(g), f32::from(b)]
}

/// `over` (unmultiplied, `a` opaque) blended over `base`.
fn over(base: [u8; 3], c: Color32, a: f32) -> [f32; 3] {
    let c = rgb(c);
    std::array::from_fn(|k| f32::from(base[k]) + a * (c[k] - f32::from(base[k])))
}

fn near(a: [u8; 3], b: [f32; 3], tolerance: f32) -> bool {
    (0..3).all(|k| (f32::from(a[k]) - b[k]).abs() <= tolerance)
}

fn luminance(c: [f32; 3]) -> f32 {
    let lin = |v: f32| {
        let v = v / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// Every picture of the atlases a layout says it drew.
fn figs_menu(l: &Layout) -> Vec<(Rect, Fig)> {
    let mut all: Vec<(Rect, Fig)> = l.tabs.iter().filter_map(|t| t.icon).collect();
    for r in &l.rows {
        all.extend(r.lead);
        all.extend(r.badges.iter().copied());
    }
    all.extend(l.hints.iter().filter_map(|(r, f)| f.filter(|f| f.atlas != 0).map(|f| (*r, f))));
    all
}

fn figs_mini(c: &CompactLayout) -> Vec<(Rect, Fig)> {
    let mut all: Vec<(Rect, Fig)> = c.search_icon.into_iter().collect();
    for r in &c.rows {
        all.extend(r.lead);
        all.extend(r.badges.iter().copied());
    }
    all.extend(c.footer.iter().filter_map(|(r, f)| f.filter(|f| f.atlas != 0).map(|f| (*r, f))));
    all
}

/// Check 1: what the atlases' pictures add to the frame is all inside the
/// rectangles of the figures said (one pixel of the filter around), but in
/// `skip` (an open list's own marks).
fn so_nas_figuras(rel: &mut Relatorio, caso: &str, with: &Canvas, without: &Canvas, figs: &[(Rect, Fig)], s: f32, skip: Option<Rect>) {
    let boxes: Vec<_> = figs.iter().map(|(r, _)| px(*r, s)).collect();
    let skip = skip.map(|r| px(r, s));
    let mut stray = 0usize;
    for y in 0..i64::from(with.h) {
        for x in 0..i64::from(with.w) {
            let (a, b) = (with.at(x, y), without.at(x, y));
            if a == b {
                continue;
            }
            let within = |r: &(i64, i64, i64, i64)| x >= r.0 - 1 && x < r.2 + 1 && y >= r.1 - 1 && y < r.3 + 1;
            if !boxes.iter().any(within) && !skip.as_ref().is_some_and(within) {
                stray += 1;
            }
        }
    }
    rel.mede(caso, "pixels de figura fora dos retangulos", 0, stray, stray == 0);
}

/// A figure's alpha as drawn, from the frame with the atlases white and
/// without them: in the pixels of `r`, 0 to 1 of its strongest.
fn alfa_desenhado(white: &Canvas, without: &Canvas, r: (i64, i64, i64, i64)) -> Vec<f32> {
    let mut out = Vec::new();
    for y in r.1..r.3 {
        for x in r.0..r.2 {
            let (a, b) = (white.at(x, y), without.at(x, y));
            let k: f32 = (0..3).map(|c| (f32::from(a[c]) - f32::from(b[c])) / (255.0 - f32::from(b[c])).max(8.0)).sum::<f32>() / 3.0;
            out.push(k.clamp(0.0, 1.0));
        }
    }
    let most = out.iter().copied().fold(0.0f32, f32::max).max(1e-3);
    out.iter().map(|v| v / most).collect()
}

/// The kit's picture `folder/name-side.png` sampled as the card samples it
/// into the points `rect` at `s` pixels a point, over the pixels of `r`
/// (moved `dx`, `dy`): its alpha, 0 to 1.
fn alfa_do_kit(kit: &Path, folder: &str, name: &str, side: u8, rect: Rect, s: f32, r: (i64, i64, i64, i64), dx: f32, dy: f32) -> Option<Vec<f32>> {
    let p = look::png(look::file(&kit.join(folder).join(format!("{name}-{side}.png")))?)?;
    let t = Tex { w: p.size.0, h: p.size.1, rgba: p.rgba };
    let mut out = Vec::new();
    for y in r.1..r.3 {
        for x in r.0..r.2 {
            let (u, v) = (((x as f32 + 0.5 + dx) / s - rect.min.x) / rect.width(), ((y as f32 + 0.5 + dy) / s - rect.min.y) / rect.height());
            out.push(if (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v) { sample(&t, u, v)[3] / 255.0 } else { 0.0 });
        }
    }
    Some(out)
}

/// The overlap of two masks of alpha (the sum of the least over the sum of the most).
fn iou(a: &[f32], b: &[f32]) -> f32 {
    let (mut least, mut most) = (0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        least += x.min(*y);
        most += x.max(*y);
    }
    if most > 0.0 { least / most } else { 0.0 }
}

/// The best overlap of the kit's picture with what was drawn, within half
/// a pixel either way.
fn melhor_iou(kit: &Path, folder: &str, name: &str, fig: Fig, rect: Rect, s: f32, drawn: &[f32], r: (i64, i64, i64, i64)) -> f32 {
    let mut best = 0.0f32;
    for dy in [-0.5f32, 0.0, 0.5] {
        for dx in [-0.5f32, 0.0, 0.5] {
            if let Some(m) = alfa_do_kit(kit, folder, name, fig.atlas, rect, s, r, dx, dy) {
                best = best.max(iou(drawn, &m));
            }
        }
    }
    best
}

/// Check 1: the figure drawn in `rect` is its picture of the kit (≥ 0.80)
/// and not `wrong` (≥ 0.15 less).
#[allow(clippy::too_many_arguments)]
fn figura_certa(rel: &mut Relatorio, caso: &str, kit: &Path, white: &Canvas, without: &Canvas, (rect, fig): (Rect, Fig), wrong: Option<(&str, &str)>, s: f32) {
    let r = px(rect, s);
    let drawn = alfa_desenhado(white, without, r);
    let (folder, _) = look::entry_file(usize::from(fig.entry));
    let right = melhor_iou(kit, folder, fig.name, fig, rect, s, &drawn, r);
    rel.mede(caso, &format!("IoU {}", fig.name), ">=0.80", format!("{right:.3}"), right >= 0.80);
    if let Some((folder, name)) = wrong {
        let bad = melhor_iou(kit, folder, name, fig, rect, s, &drawn, r);
        rel.mede(caso, &format!("IoU errado {name}"), format!("<={:.3}", right - 0.15), format!("{bad:.3}"), bad <= right - 0.15);
    }
}

/// Check 2: the focus ring's middle (`t` pixels wide, `t` from the line)
/// is the focus colour, opaque; its gap is not. The ring's pixel.
fn anel(rel: &mut Relatorio, caso: &str, c: &Canvas, row: Rect, s: f32) -> [u8; 3] {
    let t = look::ring_width(s) * s;
    let x = (row.center().x * s) as i64;
    let top = (row.min.y * s).round() as i64;
    // (The two pixels about its middle line: one of them is its core.)
    let middle = top - (1.5 * t).round() as i64;
    let ring = [c.at(x, middle - 1), c.at(x, middle)].into_iter().min_by_key(|p| far(*p, colour::FOCUS)).unwrap();
    rel.mede(caso, "anel #FFD09A opaco", "<=6", far(ring, colour::FOCUS), far(ring, colour::FOCUS) <= 6);
    let gap = c.at(x, top - 1);
    rel.mede(caso, "folga do anel sem a cor", ">30", far(gap, colour::FOCUS), far(gap, colour::FOCUS) > 30);
    ring
}

/// Check 3: the pointer's light changes only its line, nothing a point
/// outside it, by 9% of the text's colour, no outline.
fn sobre(rel: &mut Relatorio, caso: &str, with: &Canvas, without: &Canvas, row: Rect, label: Rect, s: f32) {
    let (x0, y0, x1, y1) = px(row, s);
    let pt = s.ceil() as i64;
    let mut outside = 0usize;
    for y in (y0 - 4 * pt).max(0)..(y1 + 4 * pt).min(i64::from(with.h)) {
        for x in (x0 - 4 * pt).max(0)..(x1 + 4 * pt).min(i64::from(with.w)) {
            let inner = x >= x0 && x < x1 && y >= y0 && y < y1;
            if !inner && with.at(x, y) != without.at(x, y) {
                outside += 1;
            }
        }
    }
    rel.mede(caso, "sobre: mudanca fora da linha", 0, outside, outside == 0);
    // (Away from the words and the round corner.)
    let (x, y) = (((row.min.x + 8.0) * s) as i64, (label.center().y * s) as i64);
    let (a, b) = (with.at(x, y), without.at(x, y));
    let want = over(b, colour::TEXT, 0.09);
    rel.mede(caso, "sobre: base+9% texto", format!("{want:.0?}"), format!("{a:?}"), near(a, want, 3.0));
}

/// Check 10: the pieces of a line never cross, and stay in it and in the panel.
fn sem_sobreposicao(rel: &mut Relatorio, caso: &str, rows: &[RowRects], panel: Rect) {
    let mut bad = Vec::new();
    for r in rows.iter().filter(|r| !r.header) {
        let mut parts: Vec<(&str, Rect)> = vec![("label", r.label)];
        parts.extend(r.value.map(|v| ("value", v)));
        parts.extend(r.ladder.iter().filter_map(|d| Some(("steps", d.steps.first()?.union(*d.steps.last()?)))));
        parts.extend(r.badges.iter().map(|(b, _)| ("badge", *b)));
        parts.extend(r.lead.map(|(b, _)| ("lead", b)));
        parts.extend(r.left.map(|v| ("left", v)));
        parts.extend(r.right.map(|v| ("right", v)));
        for (i, (na, a)) in parts.iter().enumerate() {
            for (nb, b) in &parts[i + 1..] {
                if a.shrink(0.25).intersects(b.shrink(0.25)) {
                    bad.push(format!("{} {na}x{nb}", r.at));
                }
            }
            // (The arrows' area may pass the line's height; not its width.)
            let room = if na.starts_with('l') && *na != "label" || *na == "right" { r.row.expand2(Vec2::new(0.5, 8.0)) } else { r.row.expand(0.5) };
            if !room.contains_rect(*a) || !panel.contains_rect(*a) {
                bad.push(format!("{} {na} fora", r.at));
            }
        }
    }
    rel.mede(caso, "pecas da linha sem sobreposicao", "nenhuma", bad.join(","), bad.is_empty());
}

/// Check 11: the layout in points is the same at 1080p and at 4K.
fn mesmo_layout(rel: &mut Relatorio, caso: &str, a: &[RowRects], b: &[RowRects]) {
    let same = a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let close = |p: Rect, q: Rect| (p.min - q.min).length() < 0.01 && (p.max - q.max).length() < 0.01;
            x.at == y.at && close(x.row, y.row) && close(x.label, y.label)
        });
    let first = a.iter().zip(b).find(|(x, y)| (x.at, x.row, x.label) != (y.at, y.row, y.label));
    let said = if same { "igual".to_owned() } else { format!("diferente ({} x {} linhas; {first:?})", a.len(), b.len()) };
    rel.mede(caso, "layout em pt igual 1080p/4K", "igual", said, same);
}

fn layout(frame: &Frame) -> &Layout {
    match frame.laid.as_ref() {
        Some(Laid::Menu(l)) => l,
        _ => panic!("the menu's layout"),
    }
}

fn layout_mini(frame: &Frame) -> &CompactLayout {
    match frame.laid.as_ref() {
        Some(Laid::Compact(l)) => l,
        _ => panic!("the small window's layout"),
    }
}

/// The folder the pictures go to, if one is asked for.
fn saida() -> Option<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LARP_F10_RENDER_DIR")?);
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn guarda(out: Option<&Path>, name: &str, c: &Canvas) {
    if let Some(dir) = out {
        c.save(&dir.join(name));
    }
}

/// A part of a picture around `r` (points), four times larger.
fn guarda_zoom(out: Option<&Path>, name: &str, c: &Canvas, r: Rect, s: f32) {
    if out.is_some() {
        let (x0, y0, x1, y1) = px(r.expand(12.0), s);
        guarda(out, name, &c.zoom((x0, y0, x1, y1), 4));
    }
}

/// The art and the kit, or why the check is skipped.
fn arte() -> Option<(Art, PathBuf)> {
    let Some(kit) = super::look::tests::kit() else {
        eprintln!("render check: no kit (LARP_F10_KIT, else X:\\favela\\launcher\\assets\\ui): skipped");
        return None;
    };
    let art = Art::read(Some(&kit));
    if !art.entries.iter().all(|&e| e) {
        eprintln!("render check: the kit lacks pictures");
    }
    Some((art, kit))
}

/// The F10 menu at `size` over `scene` in `modo`: checks 1, 2, 3 (with the
/// pointer), 9, 10 and 12; the frame's layout and canvas.
#[allow(clippy::too_many_arguments)]
fn caso_f10(rel: &mut Relatorio, p: &mut Pintor, kit: &Path, out: Option<&Path>, size: (u32, u32), scene: Cena, modo: Modo, full: bool) -> (Layout, Canvas) {
    let caso = format!("f10-{}x{}-{}-{}", size.0, size.1, scene.name(), modo.name());
    let screen = tela_f10(modo);
    let shown = Shown::Menu(screen.clone());
    let (frame, canvas) = p.quadro(&shown, size, scene);
    let l = layout(&frame).clone();
    let s = frame.scale;
    guarda(out, &format!("{caso}.png"), &canvas);
    rel.mede(&caso, "Frame.scale", size.1 as f32 / 1080.0, s, (s - size.1 as f32 / 1080.0).abs() < 1e-4);
    // 1. The pictures: only in their rectangles, of the right atlas, the right ones.
    let figs = figs_menu(&l);
    let mut without = cena(scene, size.0, size.1);
    rasteriza(&mut without, &frame, &p.tex.atlases(false));
    so_nas_figuras(rel, &caso, &canvas, &without, &figs, s, None);
    let want_atlas = if s * 24.0 > 32.5 { 64 } else { 32 };
    let tab_atlases: Vec<u8> = l.tabs.iter().filter_map(|t| t.icon.map(|(_, f)| f.atlas)).collect();
    rel.mede(&caso, "atlas dos icones de aba", want_atlas, format!("{tab_atlases:?}"), tab_atlases.len() == 16 && tab_atlases.iter().all(|&a| a == want_atlas));
    if full || modo == Modo::Controle {
        let mut white = cena(scene, size.0, size.1);
        rasteriza(&mut white, &frame, &p.tex.atlases(true));
        let online = l.tabs[2].icon.expect("Online's icon");
        figura_certa(rel, &caso, kit, &white, &without, online, Some(("", "ic-mods")), s);
        let rede = l.tabs[3].icon.expect("Rede's icon");
        figura_certa(rel, &caso, kit, &white, &without, rede, Some(("", "ic-desempenho")), s);
        let selo = l.rows.iter().find(|r| r.at == 1).and_then(|r| r.badges.first().copied()).expect("a seal");
        figura_certa(rel, &caso, kit, &white, &without, selo, None, s);
    }
    // 2. The focus ring around the fourth line.
    let chosen = l.rows.iter().find(|r| r.at == 3).expect("the chosen line").clone();
    anel(rel, &caso, &canvas, chosen.row, s);
    guarda_zoom(out, &format!("zoom-{caso}-anel.png"), &canvas, chosen.row, s);
    // 3. The pointer.
    if modo == Modo::MouseSobre {
        let mut calm = screen.clone();
        calm.hover = None;
        let (_, base) = p.quadro(&Shown::Menu(calm), size, scene);
        let row = l.rows.iter().find(|r| r.at == 7).expect("the line under the pointer");
        sobre(rel, &caso, &canvas, &base, row.row, row.label, s);
        let ring = anel(rel, &format!("{caso}-foco-continua"), &canvas, chosen.row, s);
        let _ = ring;
    }
    // 5. The arrows (40 by 36), and none written.
    let (left, right) = (chosen.left.expect("‹"), chosen.right.expect("›"));
    let sizes_ok = [left, right].iter().all(|r| (r.size() - look::STEP).length() < 0.01);
    rel.mede(&caso, "setas 40x36", "40x36", format!("{:?}", right.size()), sizes_ok);
    let written = l.texts.iter().any(|(_, t)| t.contains(['\u{2039}', '\u{203a}', '\u{ab}', '\u{bb}']));
    rel.mede(&caso, "nenhum ‹ › em texto", "nenhum", written, !written);
    guarda_zoom(out, &format!("zoom-{caso}-setas.png"), &canvas, left.union(right), s);
    // 6. The bar (thirty lines roll).
    match l.scroll {
        Some(bar) => {
            let ok = (bar.area.width() - look::SCROLL_AREA).abs() < 0.01
                && (bar.track.width() - look::TRACK).abs() < 0.01
                && bar.thumb.height() >= look::THUMB_LEAST - 0.01
                && bar.thumb.height() <= bar.track.height() + 0.01;
            rel.mede(&caso, "rolagem 24/8/puxador>=32", "24/8/>=32", format!("{:.1}/{:.1}/{:.1}", bar.area.width(), bar.track.width(), bar.thumb.height()), ok);
            let thumb = canvas.at((bar.thumb.center().x * s) as i64, (bar.thumb.center().y * s) as i64);
            rel.mede(&caso, "puxador #C7B4B2", "<=6", far(thumb, colour::TEXT_2), far(thumb, colour::TEXT_2) <= 6);
            let covers = l.rows.iter().any(|r| r.row.max.x > bar.area.min.x + 0.01);
            rel.mede(&caso, "rolagem nao cobre linhas", false, covers, !covers);
            guarda_zoom(out, &format!("zoom-{caso}-rolagem.png"), &canvas, bar.area, s);
        }
        None => rel.mede(&caso, "rolagem com 30 linhas", "barra", "nenhuma", false),
    }
    // 9. The panel's corner (the 23:40 update: 32 points at 100%).
    if let Some(nine) = l.nine {
        let corner = nine[0].width() * s;
        let want = look::PANEL_CORNER * s;
        rel.mede(&caso, "canto do 9-slice em px", want, format!("{corner:.2}"), (corner - want).abs() < 0.01);
    }
    let inner = l.panel.shrink(look::PANEL_CORNER - look::PANEL_EXPAND);
    let invade = l.rows.iter().any(|r| !inner.contains_rect(r.row));
    rel.mede(&caso, "linhas fora dos cantos", false, invade, !invade);
    // 10. No overlap.
    sem_sobreposicao(rel, &caso, &l.rows, l.panel);
    // 12. The footer, by the device.
    let names: Vec<&str> = l.hints.iter().filter_map(|(_, f)| f.map(|f| f.name)).collect();
    let (want, words): (&[&str], &[&str]) = match modo {
        Modo::ControlePs => (&["ps-cruz", "ps-circulo", "ps-l1", "ps-r1"], &[]),
        Modo::Teclado => (&["teclas/tecla-esc-evenodd.png", "teclas/tecla-pgup.png", "teclas/tecla-del.png", "teclas/tecla-tampa.png"], &["Enter"]),
        _ => (&["pad-a", "pad-b", "pad-lb", "pad-rb"], &[]),
    };
    let has_all = want.iter().all(|w| names.contains(w)) && words.iter().all(|w| l.texts.iter().any(|(_, t)| t == w));
    rel.mede(&caso, "rodape por aparelho", want.join("+"), names.join("+"), has_all);
    if matches!(modo, Modo::Controle | Modo::MouseSobre | Modo::MousePressionado) {
        let ps = l.texts.iter().any(|(_, t)| t.contains(['\u{2715}', '\u{25a1}', '\u{25b3}', '\u{25cb}']));
        rel.mede(&caso, "Xbox sem ✕□△○ no texto", false, ps, !ps);
    }
    (l, canvas)
}

/// The small window at `size` over `scene`: checks 1, 2, 5, 6, 10.
#[allow(clippy::too_many_arguments)]
fn caso_mini(rel: &mut Relatorio, p: &mut Pintor, out: Option<&Path>, size: (u32, u32), scene: Cena, modo: Modo, scale: f32, opacity: f32, place: Place) -> (CompactLayout, Canvas) {
    let caso = format!(
        "mini-{}x{}-{}-{}-s{:03}-o{:02}{}",
        size.0,
        size.1,
        scene.name(),
        modo.name(),
        (scale * 100.0).round(),
        (opacity * 100.0).round(),
        if place == Place::Top { "-topo" } else { "" }
    );
    let shown = Shown::Compact(mini(modo, scale, opacity, place));
    let (frame, canvas) = p.quadro(&shown, size, scene);
    let c = layout_mini(&frame).clone();
    let s = frame.scale;
    guarda(out, &format!("{caso}.png"), &canvas);
    let mut without = cena(scene, size.0, size.1);
    rasteriza(&mut without, &frame, &p.tex.atlases(false));
    so_nas_figuras(rel, &caso, &canvas, &without, &figs_mini(&c), s, c.dropdown.as_ref().map(|d| d.panel));
    rel.mede(&caso, "lupa na busca", "ic-busca", format!("{:?}", c.search_icon.map(|f| f.1.name)), c.search_icon.is_some_and(|f| f.1.name == "ic-busca"));
    let chosen = c.rows.iter().find(|r| r.at == 3).expect("the chosen line").clone();
    anel(rel, &caso, &canvas, chosen.row, s);
    // 5. Arrows of 24 points of a 1080 picture at the least, at 85% too.
    let base = size.1 as f32 / 1080.0;
    for r in [chosen.left, chosen.right].into_iter().flatten() {
        let (w, h) = (r.width() * s / base, r.height() * s / base);
        rel.mede(&caso, "seta >=24x24 pt", ">=24", format!("{w:.1}x{h:.1}"), w >= 24.0 - 0.01 && h >= 24.0 - 0.01);
    }
    // 6. The bar keeps its 24 points: no seal under it.
    match c.scroll {
        Some(bar) => {
            let under = c.rows.iter().flat_map(|r| r.badges.iter()).any(|(b, _)| b.max.x > bar.area.min.x + 0.01);
            rel.mede(&caso, "selos antes da rolagem", false, under, !under);
        }
        None => rel.mede(&caso, "rolagem com 40 linhas", "barra", "nenhuma", false),
    }
    // 10. One line for a long label, cut.
    let long = c.rows.iter().find(|r| r.at == 2).expect("the long label");
    let one = long.label.height() <= 25.0 && long.badges.first().is_none_or(|(b, _)| long.label.max.x <= b.min.x);
    rel.mede(&caso, "rotulo longo numa linha", "<=25 pt", format!("{:.1}", long.label.height()), one);
    sem_sobreposicao(rel, &caso, &c.rows, c.panel);
    (c, canvas)
}

/// §7.1, the quick part: 1080p, the dark scene, the pad; the F10 menu and
/// the small window; checks 1, 2, 3, 10 and 11 (with a 4K frame).
#[test]
fn f10_e_mini_rapido() {
    let Some((art, kit)) = arte() else { return };
    let Some(mut p) = Pintor::new(&art) else {
        eprintln!("render check: no type to write with: skipped");
        return;
    };
    let out = saida();
    let mut rel = Relatorio::default();
    let (l1080, c1080) = caso_f10(&mut rel, &mut p, &kit, out.as_deref(), (1920, 1080), Cena::Escura, Modo::Controle, false);
    caso_f10(&mut rel, &mut p, &kit, out.as_deref(), (1920, 1080), Cena::Escura, Modo::MouseSobre, false);
    caso_mini(&mut rel, &mut p, out.as_deref(), (1920, 1080), Cena::Escura, Modo::Controle, 1.0, 0.76, Place::Side);
    // 11. At 4K the same layout in points, twice the pixels.
    let frame = p.frame(&Shown::Menu(tela_f10(Modo::Controle)), (3840, 2160));
    let l4k = layout(&frame);
    rel.mede("4K", "Frame.scale", 2.0, frame.scale, (frame.scale - 2.0).abs() < 1e-6);
    mesmo_layout(&mut rel, "4K", &l1080.rows, &l4k.rows);
    let ring = |l: &Layout, s: f32| l.rows.iter().find_map(|r| r.ring).map(|r| px(r, s));
    let (a, b) = (ring(&l1080, 1.0).unwrap(), ring(l4k, 2.0).unwrap());
    let twice = [(a.0, b.0), (a.1, b.1), (a.2, b.2), (a.3, b.3)].iter().all(|(x, y)| (2 * x - y).abs() <= 1);
    rel.mede("4K", "anel 2x em px", format!("{a:?}x2"), format!("{b:?}"), twice);
    let atlas = l4k.tabs.iter().filter_map(|t| t.icon).all(|(_, f)| f.atlas == 64);
    rel.mede("4K", "icones de aba do atlas 64", true, atlas, atlas);
    let _ = c1080;
    rel.termina(out.as_deref());
}

/// The notice of an achievement (20/12): with its picture and with ours, at
/// 1080p and 4K, over both scenes, in Portuguese and English, with long
/// words, and over the small window. The picture is there (its own colours in
/// its place), nothing is cut, and the next notice's takes its place in the
/// same texture. A picture of the player's own copy may be named for a local
/// proof (`LARP_NOTICE_ART`: a folder with `<id>.png`; `LARP_NOTICE_ID`); it
/// is never kept in the repository.
#[test]
fn aviso_de_conquista_com_e_sem_arte() {
    use super::{Badge, Toast};
    use super::notice_art::{self, Had};
    let art = Art::read(super::look::tests::kit().as_deref());
    let Some(mut p) = Pintor::new(&art) else {
        eprintln!("render check: no type to write with: skipped");
        return;
    };
    let out = saida();
    let out = out.as_deref();
    let mut rel = Relatorio::default();
    let dir = notice_art::tests::folder("desenho");
    let id = std::env::var("LARP_NOTICE_ID").unwrap_or_else(|_| "3".into());
    let own = std::env::var_os("LARP_NOTICE_ART").map_or_else(|| dir.clone(), PathBuf::from);
    notice_art::tests::made_up(&dir.join("3.png"), 1920, 1080);
    notice_art::tests::made_up(&dir.join("favela.menu-do-motor.png"), 250, 250);
    let wait = std::time::Duration::from_secs(60);
    let (with, had) = notice_art::ready(Some(own), &id, wait);
    assert_eq!(had, Had::Own, "{id}");
    let (square, had) = notice_art::ready(Some(dir.clone()), "favela.menu-do-motor", wait);
    assert_eq!(had, Had::Own);
    let (without, had) = notice_art::ready(Some(dir.clone()), "999", wait);
    assert_eq!(had, Had::Missing);
    let _ = std::fs::remove_dir_all(&dir);
    let toast = |says: &str, title: &str, about: &str, art: &notice_art::Art, own: bool| Toast {
        says: says.into(),
        title: title.into(),
        about: about.into(),
        art: art.clone(),
        own,
        special: false,
        clock: super::slide::Clock::of(false),
        badge: None,
    };
    let (pt, en) = ("Conquista desbloqueada  \u{b7}  20 pontos", "Achievement unlocked  \u{b7}  20 points");
    // The platinum's, with the words the game shows. Its picture comes from
    // the launcher: named here (`LARP_NOTICE_PLATINUM`, a folder with
    // `favela.platina.png`), else ours.
    let words = |tag: &str, key: &str| {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../locales/{tag}.json"));
        let text = std::fs::read_to_string(file).unwrap();
        let from = text.split_once(&format!("\"achievement.platinum{key}\": \"")).unwrap_or_else(|| panic!("{tag} {key}")).1;
        from.split_once("\",").unwrap().0.to_owned()
    };
    let (platinum_art, had) = notice_art::ready(std::env::var_os("LARP_NOTICE_PLATINUM").map(PathBuf::from), crate::achievements::PLATINUM, wait);
    let platinum_own = had == Had::Own;
    let platinum = |n: usize, art: &notice_art::Art, own: bool| {
        let (tag, about) = [("pt-BR", ".about"), ("en", ".about"), ("pt-BR", ".about_from_save")][n];
        Toast { special: true, ..toast(&words(tag, ""), &words(tag, ".title"), &words(tag, about), art, own) }
    };
    let long = "Um nome de conquista muito comprido, desses que não cabem numa linha só do aviso de jeito nenhum";
    let cases = [
        ("pt-com-arte", toast(pt, "Conquista de teste", "Fez o que a conquista pedia.", &with, true)),
        ("en-com-arte", toast(en, "Test achievement", "Did what the achievement asked for.", &with, true)),
        ("pt-sem-arte", toast(pt, "Conquista de teste", "Fez o que a conquista pedia.", &without, false)),
        ("en-sem-arte", toast(en, "Test achievement", "Did what the achievement asked for.", &without, false)),
        ("pt-favela", toast("Conquista desbloqueada", "Por dentro do motor", "Abriu o menu do motor (F10).", &square, true)),
        ("pt-longo", toast(pt, long, &format!("{long}. {long}."), &without, false)),
        ("pt-so-nome", toast("Conquista desbloqueada", "Conquista #13", "", &without, false)),
        ("pt-platina", platinum(0, &platinum_art, platinum_own)),
        ("en-platina", platinum(1, &platinum_art, platinum_own)),
        ("pt-platina-sem-arte", platinum(0, &notice_art::moonlit(), false)),
        ("pt-platina-do-save", platinum(2, &platinum_art, platinum_own)),
    ];
    for size in [(1920u32, 1080u32), (3840, 2160)] {
        for scene in [Cena::Clara, Cena::Escura] {
            for (name, toast) in &cases {
                let caso = format!("aviso-{}x{}-{}-{name}", size.0, size.1, scene.name());
                let (frame, canvas) = p.quadro(&Shown::Toast(toast.clone()), size, scene);
                let mut all = Rect::NOTHING;
                let mut pictures = Vec::new();
                for part in &frame.notice.as_ref().unwrap().primitives {
                    let egui::epaint::Primitive::Mesh(mesh) = &part.primitive else { continue };
                    let Some(tex) = p.tex.0.get(&mesh.texture_id) else {
                        rel.mede(&caso, "textura no quadro", "sim", "nao", false);
                        continue;
                    };
                    let mut of = Rect::NOTHING;
                    mesh.vertices.iter().for_each(|v| of.extend_with(v.pos));
                    all = all.union(of);
                    if (tex.w, tex.h) == notice_art::SHEET {
                        pictures.push(of);
                    }
                }
                let points = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1920.0, 1080.0));
                let right = all.min.x > 960.0 && all.max.x < 1896.0 && all.max.y < 400.0;
                rel.mede(&caso, "na lateral direita, na parte de cima", "sim", format!("{all:?}"), right);
                rel.mede(&caso, "aviso inteiro na tela", "sim", format!("{all:?}"), points.contains_rect(all));
                rel.mede(&caso, "uma imagem no aviso", 1, pictures.len(), pictures.len() == 1);
                let Some(at) = pictures.first().copied() else { continue };
                // The picture's own pixels, not the panel's nor the scene's:
                // a point in from its left edge (the cup is elsewhere).
                let sheet = toast.art.rgba();
                let k = size.1 / 1080;
                let (w, h) = (128 * k, 72 * k);
                let level = if k == 2 { (0, 216) } else { (256, 216) };
                let (left, top) = ((at.center().x - 64.0) * frame.scale, (at.center().y - 36.0) * frame.scale);
                let mut worst = 0.0f32;
                for (fx, fy) in [(0.12f32, 0.5f32), (0.2, 0.2), (0.2, 0.8), (0.75, 0.15), (0.12, 0.35)] {
                    let (mut a, mut b) = ([0.0f32; 3], [0.0f32; 3]);
                    for dy in -2i64..=2 {
                        for dx in -2i64..=2 {
                            let (x, y) = ((fx * w as f32) as i64 + dx, (fy * h as f32) as i64 + dy);
                            let drawn = canvas.at(left.round() as i64 + x, top.round() as i64 + y);
                            let from = (((level.1 as i64 + y) * i64::from(notice_art::SHEET.0) + level.0 as i64 + x) * 4) as usize;
                            for c in 0..3 {
                                a[c] += f32::from(drawn[c]) / 25.0;
                                b[c] += f32::from(sheet[from + c]) / 25.0;
                            }
                        }
                    }
                    worst = (0..3).map(|c| (a[c] - b[c]).abs()).fold(worst, f32::max);
                }
                rel.mede(&caso, "a imagem desenhada e a da conquista", "<=24", format!("{worst:.1}"), worst <= 24.0);
                guarda(out, &format!("{caso}.png"), &canvas);
                guarda(out, &format!("{caso}-recorte.png"), &canvas.zoom(px(all.expand(24.0), frame.scale), 1));
            }
        }
    }
    // What is no achievement: the small pill with its badge, whole and
    // without a picture, smaller than an achievement's.
    for size in [(1920u32, 1080u32), (3840, 2160)] {
        for scene in [Cena::Clara, Cena::Escura] {
            for (name, says, title, badge) in [
                ("pt-bandeira", "Anotado no log", "Momento 3 marcado", Badge::Flag),
                ("pt-bateria", "Bateria do controle", "Controle 1: bateria 25 %", Badge::Battery),
            ] {
                let caso = format!("aviso-{}x{}-{}-{name}", size.0, size.1, scene.name());
                let (frame, canvas) = p.quadro(&Shown::Toast(Toast::other(says.into(), title.into(), badge)), size, scene);
                let (mut all, mut pictures) = (Rect::NOTHING, 0);
                for part in &frame.notice.as_ref().unwrap().primitives {
                    let egui::epaint::Primitive::Mesh(mesh) = &part.primitive else { continue };
                    mesh.vertices.iter().for_each(|v| all.extend_with(v.pos));
                    pictures += usize::from(p.tex.0.get(&mesh.texture_id).is_some_and(|t| (t.w, t.h) == notice_art::SHEET));
                }
                let points = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1920.0, 1080.0));
                let fits = all.is_positive() && points.contains_rect(all) && all.height() < 96.0;
                rel.mede(&caso, "aviso inteiro, menor que o de conquista", "sim", format!("{all:?}"), fits);
                rel.mede(&caso, "sem imagem de conquista", 0, pictures, pictures == 0);
                guarda(out, &format!("{caso}.png"), &canvas);
                guarda(out, &format!("{caso}-recorte.png"), &canvas.zoom(px(all.expand(24.0), frame.scale), 1));
            }
        }
    }
    // Every notice's picture went into one texture.
    let sheets = p.tex.0.values().filter(|t| (t.w, t.h) == notice_art::SHEET).count();
    rel.mede("aviso", "texturas da imagem do aviso", 1, sheets, sheets == 1);
    // With the small window, each at its size.
    let small = Shown::Compact(mini(Modo::Controle, 1.5, 0.76, Place::Side));
    let frame = p.look.frame_over(&small, Some(&cases[0].1), (1920, 1080), p.time + 5.0);
    p.tex.aplica(&frame);
    let mut canvas = cena(Cena::Escura, 1920, 1080);
    rasteriza(&mut canvas, &frame, &p.tex);
    guarda(out, "aviso-1920x1080-sobre-a-janelinha.png", &canvas);
    rel.termina(out);
}

/// The notice's coming and going (20/12), a sheet of moments at 1080p and 4K
/// over both scenes: it enters from past the right edge, is in its place when
/// the time says, is lit once and leaves by the same edge; the rest of the
/// picture is the scene's, to the pixel, in every moment (no trail). The
/// small one goes the same way, and at rest it is clear of F9's panel and of
/// the small window.
#[test]
fn aviso_entra_e_sai_pela_lateral_direita() {
    use super::notice_art;
    use super::retrato::rasteriza_em;
    use super::slide::{self, COMES, GOES, Pose};
    use super::{Badge, Toast};
    let art = Art::read(super::look::tests::kit().as_deref());
    let Some(mut p) = Pintor::new(&art) else {
        eprintln!("render check: no type to write with: skipped");
        return;
    };
    let out = saida();
    let out = out.as_deref();
    let mut rel = Relatorio::default();
    let dir = notice_art::tests::folder("deslize");
    notice_art::tests::made_up(&dir.join("3.png"), 1920, 1080);
    let (own, _) = notice_art::ready(Some(dir.clone()), "3", std::time::Duration::from_secs(60));
    let _ = std::fs::remove_dir_all(&dir);
    let big = Toast {
        says: "Conquista desbloqueada  \u{b7}  20 pontos".into(),
        title: "Conquista de teste".into(),
        about: "Fez o que a conquista pedia.".into(),
        art: own,
        own: true,
        special: false,
        clock: slide::Clock::of(false),
        badge: None,
    };
    let small = Toast::other("Anotado no log".into(), "Momento 3 marcado".into(), Badge::Flag);
    // (Milliseconds after it came; or, below zero, after it began to go.)
    let moments = [0i32, 50, 100, 200, 350, 600, 750, 850, 950, 1300, 4000, -100, -200, -300, -360, -400];
    let pose_at = |ms: i32| {
        if ms >= 0 { slide::pose(ms as f32 / 1000.0, None, false, false) } else { slide::pose(5.6, Some(-ms as f32 / 1000.0), false, false) }
    };
    assert_eq!((COMES.as_millis(), GOES.as_millis()), (600, 400), "the moments above are of these times");
    for size in [(1920u32, 1080u32), (3840, 2160)] {
        let k = size.1 / 1080;
        for scene in [Cena::Clara, Cena::Escura] {
            let empty = cena(scene, size.0, size.1);
            for (name, toast) in [("conquista", &big), ("bandeira", &small)] {
                let caso = format!("deslize-{}x{}-{}-{name}", size.0, size.1, scene.name());
                let frame = p.frame(&Shown::Toast(toast.clone()), size);
                let card = frame.notice.as_ref().unwrap().card;
                // The part of the picture on the sheet: the side, the same at both sizes.
                let part = (i64::from(1240 * k), i64::from(90 * k), i64::from(size.0), i64::from(250 * k));
                let (tw, th) = ((part.2 - part.0) as u32, (part.3 - part.1) as u32);
                let (cols, gap) = (4u32, 6 * k);
                let rows = (moments.len() as u32).div_ceil(cols);
                let mut sheet = Canvas { w: cols * (tw + gap) - gap, h: rows * (th + gap) - gap, px: Vec::new() };
                sheet.px = vec![[200, 40, 200]; (sheet.w * sheet.h) as usize];
                let mut lefts = Vec::new();
                for (i, &ms) in moments.iter().enumerate() {
                    let pose = pose_at(ms);
                    let mut canvas = empty.clone();
                    rasteriza_em(&mut canvas, &frame, &p.tex, pose, None);
                    // What changed of the scene: nothing but the card where it is now.
                    let (mut left, mut stray) = (i64::from(size.0), 0u32);
                    let at = pose.map(|pose| card.rect.translate(card.at(card.rest(None, None), pose).by).expand(2.0 * k as f32));
                    for (n, (a, b)) in canvas.px.iter().zip(&empty.px).enumerate() {
                        if a != b {
                            let (x, y) = (n as u32 % size.0, n as u32 / size.0);
                            left = left.min(i64::from(x));
                            stray += u32::from(!at.is_some_and(|r| r.contains(egui::pos2(x as f32, y as f32))));
                        }
                    }
                    rel.mede(&format!("{caso} {ms} ms"), "fora do cartao, so a cena", 0, stray, stray == 0);
                    lefts.push(left);
                    let tile = canvas.zoom(part, 1);
                    let (ox, oy) = ((i as u32 % cols) * (tw + gap), (i as u32 / cols) * (th + gap));
                    for y in 0..th {
                        let to = ((oy + y) * sheet.w + ox) as usize;
                        sheet.px[to..to + tw as usize].copy_from_slice(&tile.px[(y * tw) as usize..((y + 1) * tw) as usize]);
                    }
                }
                let width = i64::from(size.0);
                let place = lefts[5];
                rel.mede(&caso, "antes de entrar, nada na tela", width, lefts[0], lefts[0] == width);
                rel.mede(&caso, "entra da direita, sempre para dentro", "sim", format!("{:?}", &lefts[..6]), lefts[..6].windows(2).all(|w| w[1] < w[0]));
                rel.mede(&caso, "parado depois de entrar", place, format!("{:?}", &lefts[5..11]), lefts[5..11].iter().all(|l| *l == place));
                rel.mede(&caso, "sai pela direita, sempre para fora", "sim", format!("{:?}", &lefts[10..]), lefts[10..].windows(2).all(|w| w[1] > w[0]) && lefts[15] == width);
                guarda(out, &format!("{caso}.png"), &sheet);
            }
        }
        // Whole pictures, in its place: alone with F9's panel in that corner
        // (the dark box stands for it), and with the small window.
        let s = k as f32;
        let f9 = Rect::from_min_size(egui::pos2(size.0 as f32 - 436.0 * s, 16.0 * s), Vec2::new(420.0, 300.0) * s);
        let window = Shown::Compact(mini(Modo::Controle, 1.0, 0.76, Place::Side));
        for (name, shown, over, panel) in
            [("com-f9", Shown::Toast(big.clone()), None, Some(f9)), ("com-janela", window, Some(&big), None)]
        {
            let caso = format!("deslize-{}x{}-{name}", size.0, size.1);
            p.time += 10.0;
            let frame = p.look.frame_over(&shown, over, size, p.time);
            p.tex.aplica(&frame);
            let n = frame.notice.as_ref().unwrap();
            let at = Rect::from_min_size(n.card.rest(panel, None), n.card.rect.size());
            let covers = [panel, n.card.window].into_iter().flatten().any(|t| t.intersects(at));
            rel.mede(&caso, "nao cobre", false, covers, !covers);
            let mut canvas = cena(Cena::Escura, size.0, size.1);
            rasteriza_em(&mut canvas, &frame, &p.tex, Some(Pose::REST), panel);
            if let Some(r) = panel {
                for y in r.min.y as u32..r.max.y as u32 {
                    let row = (y * size.0) as usize;
                    canvas.px[row + r.min.x as usize..row + r.max.x as usize].fill([40, 44, 60]);
                }
            }
            guarda(out, &format!("{caso}.png"), &canvas);
        }
    }
    rel.termina(out);
}

/// §7.1, the whole matrix: {1080p, 4K} × {light, dark} × {pad, keyboard,
/// pointer over, pointer pressed} × {F10, small window}; the size and the
/// opacity at 1080p in both scenes; the opacity's glass over black and
/// white; the list open; zoomed parts; `relatorio.txt`.
#[test]
#[ignore = "F10 render check: imagens e medidas; roda pela fila"]
fn f10_render_completo() {
    let Some((art, kit)) = arte() else { return };
    let Some(mut p) = Pintor::new(&art) else {
        eprintln!("render check: no type to write with: skipped");
        return;
    };
    let out = saida();
    let out = out.as_deref();
    let mut rel = Relatorio::default();
    let modes = [Modo::Controle, Modo::ControlePs, Modo::Teclado, Modo::MouseSobre, Modo::MousePressionado];
    let mut rings: HashMap<String, [u8; 3]> = HashMap::new();
    for size in [(1920u32, 1080u32), (3840, 2160)] {
        for scene in [Cena::Clara, Cena::Escura] {
            for modo in modes {
                let (l, canvas) = caso_f10(&mut rel, &mut p, &kit, out, size, scene, modo, true);
                let chosen = l.rows.iter().find(|r| r.at == 3).unwrap();
                let at = (chosen.row.center().x * l.scale) as i64;
                let middle = (chosen.row.min.y * l.scale).round() as i64 - (1.5 * look::ring_width(l.scale) * l.scale).round() as i64;
                rings.insert(format!("{}x{}-{}-{}", size.0, size.1, scene.name(), modo.name()), canvas.at(at, middle));
                caso_mini(&mut rel, &mut p, out, size, scene, modo, 1.0, 0.76, Place::Side);
            }
            // 2. The ring is the same over both scenes and with pad and keyboard.
        }
        let key = |scene: &str, modo: &str| rings.get(&format!("{}x{}-{scene}-{modo}", size.0, size.1)).copied();
        let same = [key("clara", "controle"), key("escura", "controle"), key("clara", "teclado"), key("escura", "teclado")];
        let ok = same.iter().all(|r| r.is_some_and(|r| far(r, colour::FOCUS) <= 6));
        rel.mede(&format!("{}x{}", size.0, size.1), "anel igual nas cenas e aparelhos", "#FFD09A", format!("{same:?}"), ok);
        arrows_and_bar(&mut rel, &mut p, out, size);
        lists(&mut rel, &mut p, out, size);
    }
    // 8 and 9. The size and the opacity at 1080p.
    for scene in [Cena::Clara, Cena::Escura] {
        for (scale, opacity) in [(0.85f32, 0.76f32), (1.5, 0.76), (1.0, 0.60), (1.0, 0.90)] {
            let caso = format!("f10-1920x1080-{}-s{:03}-o{:02}", scene.name(), (scale * 100.0).round(), (opacity * 100.0).round());
            let mut screen = tela_f10(Modo::Controle);
            (screen.ui_scale, screen.ui_opacity) = (scale, opacity);
            let (frame, canvas) = p.quadro(&Shown::Menu(screen), (1920, 1080), scene);
            let l = layout(&frame).clone();
            guarda(out, &format!("{caso}.png"), &canvas);
            let corner = l.nine.map_or(0.0, |n| n[0].width() * frame.scale);
            let want = look::PANEL_CORNER * scale;
            rel.mede(&caso, "canto do 9-slice em px", want, format!("{corner:.2}"), (corner - want).abs() < 0.01);
            let chosen = l.rows.iter().find(|r| r.at == 3).unwrap();
            anel(&mut rel, &caso, &canvas, chosen.row, frame.scale);
            sem_sobreposicao(&mut rel, &caso, &l.rows, l.panel);
            border(&mut rel, &caso, &canvas, &l, frame.scale);
            if (opacity - 0.60).abs() < 1e-3 && scene == Cena::Clara {
                contrast(&mut rel, &caso, &canvas, &l, frame.scale);
            }
            caso_mini(&mut rel, &mut p, out, (1920, 1080), scene, Modo::Controle, scale, opacity, Place::Side);
        }
        caso_mini(&mut rel, &mut p, out, (1920, 1080), scene, Modo::Controle, 1.0, 0.76, Place::Top);
    }
    glass(&mut rel, &mut p);
    rel.termina(out);
}

/// Check 9: the panel's amber edge falls at its logical edge (within the
/// art's margin: about 2 points out at the update's 32-point corner).
fn border(rel: &mut Relatorio, caso: &str, c: &Canvas, l: &Layout, s: f32) {
    let y = (l.panel.center().y * s) as i64;
    let from = ((l.panel.min.x - 6.0) * s) as i64;
    let to = ((l.panel.min.x + 2.0) * s) as i64;
    let amber = (from..to).find(|&x| {
        let p = c.at(x, y);
        p[0] > 140 && i32::from(p[0]) - i32::from(p[2]) > 50
    });
    let at = amber.map(|x| x as f32 / s - l.panel.min.x);
    rel.mede(caso, "borda ambar junto da borda do painel (pt)", "-3.5..1", format!("{at:?}"), at.is_some_and(|d| (-3.5..=1.0).contains(&d)));
}

/// Check 8: at 60% over the light scene, a label against the band behind it is 4.5 to 1 at the least.
fn contrast(rel: &mut Relatorio, caso: &str, c: &Canvas, l: &Layout, s: f32) {
    let row = l.rows.iter().find(|r| r.at == 5).unwrap();
    let ground = c.at(((row.label.min.x - 2.0) * s) as i64, (row.label.center().y * s) as i64);
    let (a, b) = (luminance(rgb(colour::TEXT)), luminance(ground.map(f32::from)));
    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
    rel.mede(caso, "contraste rotulo/faixa a 60%", ">=4.5", format!("{ratio:.2}"), ratio >= 4.5);
}

/// Check 8: the glass over black and over white is 60%, 76% and 90%
/// opaque (within 0.02, under the veil), and the ring the same at each.
fn glass(rel: &mut Relatorio, p: &mut Pintor) {
    let mut rings = Vec::new();
    for level in look::GLASS_LEVELS {
        let mut screen = tela_f10(Modo::Controle);
        screen.ui_opacity = level;
        let (frame, black) = p.quadro(&Shown::Menu(screen.clone()), (1920, 1080), Cena::Preta);
        let (_, white) = p.quadro(&Shown::Menu(screen), (1920, 1080), Cena::Branca);
        let l = layout(&frame);
        let (x, y) = (((l.panel.min.x + 12.0) * frame.scale) as i64, (l.panel.center().y * frame.scale) as i64);
        let (b, w) = (black.at(x, y), white.at(x, y));
        let veil = 1.0 - 40.0 / 255.0;
        let seen: f32 = (0..3).map(|k| 1.0 - (f32::from(w[k]) - f32::from(b[k])) / (255.0 * veil)).sum::<f32>() / 3.0;
        rel.mede("vidro", &format!("alfa a {level:.2}"), format!("{level:.2}±0.02"), format!("{seen:.3}"), (seen - level).abs() <= 0.02);
        let chosen = l.rows.iter().find(|r| r.at == 3).unwrap();
        rings.push(anel(rel, &format!("vidro-{level:.2}"), &black, chosen.row, frame.scale));
    }
    let same = rings.windows(2).all(|w| (0..3).all(|k| w[0][k].abs_diff(w[1][k]) <= 1));
    rel.mede("vidro", "anel igual nos tres niveis", "igual", format!("{rings:?}"), same);
}

/// Checks 5 and 6 at `size`: the arrows' states (pointer over: amber 20%;
/// pressed: amber, the chevron a point lower; at the last: none, faint) and
/// the thumb under the pointer and held.
fn arrows_and_bar(rel: &mut Relatorio, p: &mut Pintor, out: Option<&Path>, size: (u32, u32)) {
    let caso = format!("setas-{}x{}", size.0, size.1);
    let shown = |f: &dyn Fn(&mut Screen)| {
        let mut s = tela_f10(Modo::Controle);
        f(&mut s);
        Shown::Menu(s)
    };
    let (frame, normal) = p.quadro(&shown(&|_: &mut Screen| {}), size, Cena::Escura);
    let (_, hover) = p.quadro(&shown(&|s: &mut Screen| s.hover = Some(Hit::StepRight(3))), size, Cena::Escura);
    let (_, pressed) = p.quadro(&shown(&|s: &mut Screen| s.pressed = Some(Hit::StepRight(3))), size, Cena::Escura);
    let l = layout(&frame).clone();
    let s = frame.scale;
    let right = l.rows.iter().find(|r| r.at == 3).and_then(|r| r.right).unwrap();
    let corner = (((right.min.x + 6.0) * s) as i64, ((right.min.y + 4.0) * s) as i64);
    let n = normal.at(corner.0, corner.1);
    let base: [f32; 3] = std::array::from_fn(|k| (f32::from(n[k]) - 0.05 * rgb(colour::TEXT)[k]) / 0.95);
    let base_u8 = base.map(|v| v.round().clamp(0.0, 255.0) as u8);
    let want = over(base_u8, colour::AMBER, 0.20);
    let h = hover.at(corner.0, corner.1);
    rel.mede(&caso, "seta sobre: ambar 20%", format!("{want:.0?}"), format!("{h:?}"), near(h, want, 4.0));
    let pr = pressed.at(corner.0, corner.1);
    rel.mede(&caso, "seta pressionada: ambar", "<=6", far(pr, colour::AMBER), far(pr, colour::AMBER) <= 6);
    // The chevron's middle: a point lower pressed.
    let centroid = |c: &Canvas, ink: Color32| {
        let (x0, y0, x1, y1) = px(right, s);
        let (mut sum, mut count) = (0.0f32, 0.0f32);
        for y in y0..y1 {
            for x in x0..x1 {
                if far(c.at(x, y), ink) <= 40 {
                    sum += y as f32 + 0.5;
                    count += 1.0;
                }
            }
        }
        (count > 0.0).then(|| sum / count)
    };
    let (up, down) = (centroid(&hover, colour::WARNING), centroid(&pressed, colour::DARK));
    let moved = up.zip(down).map(|(u, d)| (d - u) / s);
    rel.mede(&caso, "chevron desce 1 pt", "1±0.5", format!("{moved:?}"), moved.is_some_and(|m| (m - 1.0).abs() <= 0.5));
    guarda_zoom(out, &format!("zoom-{caso}-pressionada.png"), &pressed, right, s);
    // At its last value: no ground, the chevron faint (the line chosen: only
    // the chosen line has its ‹ ›).
    let (frame, last) = p.quadro(
        &shown(&|s: &mut Screen| {
            s.at = 4;
            s.hover = Some(Hit::Row(4));
        }),
        size,
        Cena::Escura,
    );
    let row = layout(&frame).rows.iter().find(|r| r.at == 4).unwrap().clone();
    let (r, lft) = (row.right.unwrap(), row.left.unwrap());
    let at = |rect: Rect| last.at(((rect.min.x + 6.0) * s) as i64, ((rect.min.y + 4.0) * s) as i64);
    let fill = last.at(((row.row.min.x + 8.0) * s) as i64, ((r.min.y + 4.0) * s) as i64);
    rel.mede(&caso, "seta inativa sem fundo", format!("{fill:?}"), format!("{:?}", at(r)), near(at(r), fill.map(f32::from), 3.0));
    let lighter = (0..3).all(|k| at(lft)[k] >= fill[k]);
    rel.mede(&caso, "a outra seta com fundo", true, lighter, lighter);
    guarda_zoom(out, &format!("zoom-{caso}-inativa.png"), &last, r.union(lft), s);
    // 6. The thumb under the pointer (focus) and held (amber).
    for (hit, ink, name) in [(true, colour::FOCUS, "sobre"), (false, colour::AMBER, "arraste")] {
        let thumb = Hit::Scroll(ScrollPart::Thumb);
        let (frame, c) = p.quadro(&shown(&|s: &mut Screen| if hit { s.hover = Some(thumb) } else { s.pressed = Some(thumb) }), size, Cena::Escura);
        let bar = layout(&frame).scroll.unwrap();
        let at = c.at((bar.thumb.center().x * s) as i64, (bar.thumb.center().y * s) as i64);
        rel.mede(&caso, &format!("puxador {name}"), "<=6", far(at, ink), far(at, ink) <= 6);
    }
    // 6. A short tab: no bar.
    let mut short = tela_f10(Modo::Controle);
    short.lines.truncate(3);
    short.at = 1;
    let frame = p.frame(&Shown::Menu(short), size);
    rel.mede(&caso, "3 linhas sem rolagem", "nenhuma", format!("{:?}", layout(&frame).scroll.is_some()), layout(&frame).scroll.is_none());
}

/// Checks 4 and 7 at `size`: the open lists, the F10's and the small window's.
fn lists(rel: &mut Relatorio, p: &mut Pintor, out: Option<&Path>, size: (u32, u32)) {
    for chosen in [12usize, 13] {
        let caso = format!("lista-{}x{}-foco{chosen}", size.0, size.1);
        let (frame, canvas) = p.quadro(&Shown::Menu(tela_lista(chosen)), size, Cena::Escura);
        let l = layout(&frame).clone();
        let s = frame.scale;
        guarda(out, &format!("{caso}.png"), &canvas);
        let d = l.dropdown.clone().expect("the list");
        let room = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0 as f32, size.1 as f32) / s);
        let ok = (d.panel.width() - look::DROP_MENU.width).abs() < 0.01 && (d.panel.height() - 400.0).abs() < 0.01 && (d.header.height() - 56.0).abs() < 0.01;
        rel.mede(&caso, "lista 464x400, cabecalho 56", "464x400/56", format!("{:.1}x{:.1}/{:.1}", d.panel.width(), d.panel.height(), d.header.height()), ok);
        let items_ok = d.items.len() == 8 && d.items.iter().all(|(_, r)| (r.height() - 40.0).abs() < 0.01);
        rel.mede(&caso, "8 itens de 40", "8x40", d.items.len(), items_ok);
        let inside = room.shrink(look::DROP_MARGIN - 0.01).contains_rect(d.panel);
        rel.mede(&caso, "lista dentro da tela (16)", true, inside, inside);
        let row = l.rows.iter().find(|r| r.at == 24).unwrap();
        let item = d.items.iter().find(|(n, _)| *n == chosen).map(|(_, r)| *r).unwrap();
        let pushed = (d.panel.min.y - (room.min.y + look::DROP_MARGIN)).abs() < 0.01 || (d.panel.max.y - (room.max.y - look::DROP_MARGIN)).abs() < 0.01;
        let dy = item.center().y - (row.row.min.y + 20.0);
        rel.mede(&caso, "item alinhado ao valor (pt)", "|dy|<=1 ou empurrada", format!("{dy:.2} {pushed}"), dy.abs() <= 1.0 || pushed);
        let prefix_ok = d.prefix.is_some_and(|r| (r.size() - look::PREFIX).length() < 0.01);
        rel.mede(&caso, "prefixo 80x36", "80x36", format!("{:?}", d.prefix.map(|r| r.size())), prefix_ok);
        // 4. The value it has (the 13th): amber at 16%, at 22% where the keys are on it too; its mark.
        let current = d.items.iter().find(|(n, _)| *n == 12).map(|(_, r)| *r).unwrap();
        let plain = d.items.iter().find(|(n, _)| *n == 9).map(|(_, r)| *r).unwrap();
        let at = |r: Rect| canvas.at(((r.min.x + 28.0) * s) as i64, (r.center().y * s) as i64);
        let a = if chosen == 12 { 0.22 } else { 0.16 };
        let want = over(at(plain), colour::AMBER, a);
        rel.mede(&caso, &format!("selecao ambar {a}"), format!("{want:.0?}"), format!("{:?}", at(current)), near(at(current), want, 3.0));
        let mut without = cena(Cena::Escura, size.0, size.1);
        rasteriza(&mut without, &frame, &p.tex.atlases(false));
        let mark = (((current.min.x + 8.0) * s) as i64..((current.min.x + 24.0) * s) as i64)
            .any(|x| canvas.at(x, (current.center().y * s) as i64) != without.at(x, (current.center().y * s) as i64));
        rel.mede(&caso, "marca ✓ no valor atual", true, mark, mark);
        guarda_zoom(out, &format!("zoom-{caso}-lista.png"), &canvas, d.panel, s);
    }
    let caso = format!("lista-mini-{}x{}", size.0, size.1);
    let (frame, canvas) = p.quadro(&Shown::Compact(mini(Modo::MousePressionado, 1.0, 0.76, Place::Side)), size, Cena::Clara);
    guarda(out, &format!("{caso}.png"), &canvas);
    let d = layout_mini(&frame).dropdown.clone().expect("the list");
    let ok = (d.panel.width() - 336.0).abs() < 0.01 && (d.panel.height() - 336.0).abs() < 0.01 && d.items.iter().all(|(_, r)| (r.height() - 32.0).abs() < 0.01);
    rel.mede(&caso, "lista 336x336, itens de 32", "336x336/32", format!("{:.1}x{:.1}", d.panel.width(), d.panel.height()), ok);
}

/// FAVELA (20/12, the graphics preset): the Imagem tab as the engine's F10 builds it: the preset's
/// row first (the five steps drawn under "High com ray tracing", and what waits for the next
/// opening), the host's rays, "my Personalizado", then options (one the engine holds, one on a
/// scale). At 1080p and 4K, with the preset chosen and with another row chosen, with a step, with
/// Personalizado (no step full) and with "Abaixo de Low"; each checked for overlaps and for
/// anything cut. Pictures go to `LARP_F10_RENDER_DIR`.
#[test]
#[ignore = "F10 render check: imagens e medidas; roda pela fila"]
fn f10_predefinicao() {
    use super::Ladder;
    let Some((art, _kit)) = arte() else { return };
    let Some(mut p) = Pintor::new(&art) else {
        eprintln!("render check: no type to write with: skipped");
        return;
    };
    let out = saida();
    let out = out.as_deref();
    let mut rel = Relatorio::default();
    let scale = |steps: usize, at: Option<usize>| Some(Ladder { steps, at, outlined: false });
    let preset = |value: &str, at: Option<usize>, status: &str| Line {
        steps: true,
        about: "Cinco degraus só de qualidade, com o ray tracing ao lado. Não mexe em console, resolução, upscaler, geração de quadros, Reflex, HDR, limite, controles nem voz. Mexer em uma opção vira Personalizado.".into(),
        status: status.into(),
        seal: "na hora, refaz a imagem".into(),
        ladder: scale(5, at),
        tone: Tone::Later,
        ..linha("Predefinição gráfica", value)
    };
    for size in [(1920u32, 1080u32), (3840, 2160)] {
        for (name, value, at, status, on_row) in [
            ("high-chosen", "High com ray tracing", Some(2), "Só vale na próxima abertura do jogo: Ray tracing.  Iluminação global roda em High nesta versão.", 0usize),
            ("maximo", "Máximo sem ray tracing", Some(4), "Só vale na próxima abertura do jogo: Ray tracing, Volumetria (+2).  Iluminação global roda em High nesta versão.  Sombra RT de lâmpada roda em Low nesta versão.", 0),
            ("custom", "Personalizado", None, "", 0),
            ("below", "Abaixo de Low", None, "", 0),
            ("high-other-row", "High com ray tracing", Some(2), "", 3),
        ] {
            let mut screen = tela_f10(Modo::Controle);
            screen.tab = 8;
            screen.lines = vec![
                preset(value, at, status),
                Line { steps: true, tone: Tone::Later, seal: "ao reiniciar o jogo".into(), about: "Liga os raios nos RT Cores da placa.".into(), ..linha("Ray tracing (RT Cores)", if value.contains("sem") { "desligado" } else { "ligado" }) },
                Line { about: "As opções de qualidade como estavam antes de escolher um degrau, guardadas em meu-personalizado.ini (o lançador lê o mesmo arquivo). A, ← ou → volta a elas.".into(), ..linha("Meu Personalizado", if name == "custom" { "em uso" } else { "voltar a ele" }) },
                Line { steps: true, ladder: scale(4, Some(3)), status: "Roda em High nesta versão.".into(), about: "Luz que rebate pelo cenário.".into(), ..linha("Iluminação global", "ultra") },
                Line { steps: true, ladder: scale(4, Some(2)), ..linha("Qualidade das sombras direcionais", "high") },
                Line { steps: true, ladder: scale(4, Some(1)), ..linha("Qualidade dos reflexos", "medium") },
                Line { steps: true, ..linha("Alfa de transmissão", "alto") },
            ];
            screen.at = on_row;
            let caso = format!("f10-predefinicao-{}x{}-{name}", size.0, size.1);
            let (frame, canvas) = p.quadro(&Shown::Menu(screen), size, Cena::Escura);
            let l = layout(&frame).clone();
            guarda(out, &format!("{caso}.png"), &canvas);
            sem_sobreposicao(&mut rel, &caso, &l.rows, l.panel);
            let first = l.rows.iter().find(|r| r.at == 0).expect("the preset's row");
            let d = first.ladder.as_ref().expect("the steps");
            rel.mede(&caso, "cinco degraus na primeira linha", 5, d.steps.len(), d.steps.len() == 5);
            let full = d.full.len();
            let want = at.map_or(0, |a| a + 1);
            rel.mede(&caso, "degraus cheios", want, full, full == want);
            guarda_zoom(out, &format!("zoom-{caso}-primeira-linha.png"), &canvas, first.row, frame.scale);
        }
    }
    rel.termina(out);
}
