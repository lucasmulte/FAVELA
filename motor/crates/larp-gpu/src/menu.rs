//! FAVELA's menu over the game: a see-through panel with its tabs down the
//! left side and the chosen tab's options beside them.
//!
//! `larp_hle::settings` says what it shows ([`Screen`]) and moves through
//! it; nothing here knows an option. [`look`] lays a screen out and turns it
//! into triangles with egui (text with every accent, round corners), and
//! [`draw`] records them over the frame, blended, where the layer's other
//! panels are copied in (`crate::overlay`). A screen is laid out once: the
//! presents after it draw the same triangles until it changes.
//!
//! The look is the FAVELA launcher's: its colours, type, logo and icons, read
//! at the first opening from `LARP_MENU_ART`, else from the folder `menu-arte`
//! beside the program. A file that is not there is drawn plain or written in
//! the system's type. If the menu cannot be drawn at all, the same screen
//! shows as one of the layer's plain panels ([`plain`]).
//!
//! Adapted from the menu of our engine before this one (its `menu/desenho.rs`
//! and `menu/telas.rs`, of 02/12/2026), GPL-3.0-or-later as this repository.

pub(crate) mod draw;
mod layout;
mod look;
#[cfg(test)]
mod render_check;

use std::sync::Mutex;

use crate::overlay::{Band, Panel, Row, Span, Tone};

/// A picture of the launcher's kit: a tab's, or a group's of mods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Upscaling,
    Image,
    Light,
    Geometry,
    Textures,
    Water,
    RayTracing,
    Speed,
    Screen,
    /// The mods of the story mode.
    Mods,
    /// The pad's chord that opens the menu.
    Controle,
    /// FAVELA: the gameplay mechanics (first person, field of view, ...).
    Mechanics,
    /// Contract C13 (F10 art, 17/12): the tabs of Codex's first F10
    /// delivery not drawn yet (the screens' makers still send their stand-ins):
    /// Mods extremos, Online, Rede, and the keyboard and mouse, sound and
    /// keys pages. (The extreme groups' pictures, here before C13, are
    /// [`Pic`]s now: a group is a line's `lead`, never a tab.)
    Extreme,
    Online,
    Rede,
    KeyboardMouse,
    Som,
    Teclas,
}

/// The icons' files without their size, in [`Icon`]'s order: the kit has
/// each at 32 and 64 pixels (`ic-mods-32.png`, `ic-mods-64.png`; F10 art,
/// item A: the one drawn is chosen by its size in pixels). One the folder
/// does not have is looked for under its stand-in's name ([`ICON_STAND_IN`]).
pub(crate) const ICONS: [&str; 18] = [
    "ic-upscaling",
    "ic-imagem",
    "ic-motores",
    "ic-preparar",
    "ic-mundo",
    // (16/12, Codex's second F10 delivery: the water's own, a drop and a wave.)
    "ic-agua",
    "ic-ray-tracing",
    "ic-desempenho",
    "ic-medidores",
    // (F10 art, item A: the mods' own; `ic-trapacas` was never in the kit,
    // and the Mods, Mods extremos and Online tabs had no icon.)
    "ic-mods",
    "ic-controle",
    "ic-mecanicas",
    "ic-extremo",
    "ic-online",
    "ic-rede",
    "ic-teclado-mouse",
    "ic-som",
    "ic-teclas",
];

/// The kit's file drawn for an icon whose own file is not there (a
/// `menu-arte` folder copied before the kit had it, §4.1): the Controle and
/// Mecânicas tabs' came with Codex's first F10 delivery, the water's with
/// the second; until then the pictures drawn before. C13's tabs fall back
/// to the mods' (Mods extremos, Online), the speed's (Rede) and the gauges'
/// (the keyboard and mouse, sound and keys pages), all in the oldest folder.
pub(crate) const ICON_STAND_IN: [(Icon, &str); 9] = [
    (Icon::Controle, "ic-medidores"),
    (Icon::Mechanics, "ic-motores"),
    (Icon::Water, "ic-mods"),
    (Icon::Extreme, "ic-mods"),
    (Icon::Online, "ic-mods"),
    (Icon::Rede, "ic-desempenho"),
    (Icon::KeyboardMouse, "ic-medidores"),
    (Icon::Som, "ic-medidores"),
    (Icon::Teclas, "ic-medidores"),
];

/// Contract C13 (F10 art, 17/12): a picture of the launcher's kit other
/// than a tab's ([`Icon`]): a group's of mods (a header's `lead`), the
/// search's and the signs, a pad's kind, its battery and its speaker, the
/// mods' seals and risks, and the pads' buttons for the hints. Each is in
/// the kit at two sizes, `-32` and `-64` ([`Pic::file`] gives the name
/// without them); item A reads and draws them, with stand-ins where the
/// folder lacks one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pic {
    // The groups of mods (the kit's root): the mods' tab's and its own lists...
    GrupoJogador,
    GrupoPolicia,
    GrupoVeiculo,
    GrupoGerar,
    GrupoArmas,
    GrupoMundo,
    GrupoTempo,
    GrupoLugares,
    GrupoFavoritos,
    GrupoRecentes,
    GrupoCamera,
    GrupoClima,
    GrupoDificuldade,
    // ... and the extreme tab's (Codex's second F10 delivery).
    GrupoPersonagem,
    GrupoTamanho,
    GrupoCarros,
    GrupoDiversao,
    GrupoJanela,
    // The search and the signs.
    Busca,
    Ok,
    Aviso,
    Config,
    // A pad's kind and how it is joined.
    CtlXbox,
    CtlDualsense,
    CtlDualsenseEdge,
    CtlDualshock4,
    CtlSwitchPro,
    CtlGenerico,
    CtlTecladoMouse,
    CtlUsb,
    CtlBluetooth,
    // Its battery.
    Bat0,
    Bat25,
    Bat50,
    Bat75,
    Bat100,
    BatCarregando,
    BatComFio,
    BatDesconhecida,
    Bat0Aviso,
    Bat25Aviso,
    // Its speaker.
    SomTocando,
    SomMudo,
    SomFone,
    // The seals (folder `selos`): a mod's state and its risk.
    SeloLigado,
    SeloEsperando,
    SeloIndisponivel,
    SeloAindaNao,
    RiscoSeguro,
    RiscoCuidado,
    RiscoExtremo,
    // The pads' buttons (folder `botoes`): Xbox's and the generic ones...
    PadA,
    PadB,
    PadX,
    PadY,
    PadLb,
    PadRb,
    PadLt,
    PadRt,
    PadMenu,
    PadView,
    PadDpad,
    PadDpadCima,
    PadDpadBaixo,
    PadDpadEsq,
    PadDpadDir,
    PadAnalogicoEsq,
    PadAnalogicoDir,
    PadAnalogicoClique,
    PadAnalogicoL3,
    PadAnalogicoR3,
    // ... and PlayStation's.
    PsCruz,
    PsCirculo,
    PsQuadrado,
    PsTriangulo,
    PsL1,
    PsR1,
    PsL2,
    PsR2,
    PsOptions,
    PsCreate,
    PsTouchpad,
    PsBotaoPs,
}

impl Pic {
    /// Every picture, in its order (`Pic::ALL[p as usize] == p`).
    pub const ALL: [Pic; 83] = {
        use Pic::*;
        [
            GrupoJogador, GrupoPolicia, GrupoVeiculo, GrupoGerar, GrupoArmas, GrupoMundo, GrupoTempo, GrupoLugares,
            GrupoFavoritos, GrupoRecentes, GrupoCamera, GrupoClima, GrupoDificuldade, GrupoPersonagem, GrupoTamanho,
            GrupoCarros, GrupoDiversao, GrupoJanela, Busca, Ok, Aviso, Config, CtlXbox, CtlDualsense, CtlDualsenseEdge,
            CtlDualshock4, CtlSwitchPro, CtlGenerico, CtlTecladoMouse, CtlUsb, CtlBluetooth, Bat0, Bat25, Bat50, Bat75,
            Bat100, BatCarregando, BatComFio, BatDesconhecida, Bat0Aviso, Bat25Aviso, SomTocando, SomMudo, SomFone,
            SeloLigado, SeloEsperando, SeloIndisponivel, SeloAindaNao, RiscoSeguro, RiscoCuidado, RiscoExtremo, PadA,
            PadB, PadX, PadY, PadLb, PadRb, PadLt, PadRt, PadMenu, PadView, PadDpad, PadDpadCima, PadDpadBaixo,
            PadDpadEsq, PadDpadDir, PadAnalogicoEsq, PadAnalogicoDir, PadAnalogicoClique, PadAnalogicoL3, PadAnalogicoR3,
            PsCruz, PsCirculo, PsQuadrado, PsTriangulo, PsL1, PsR1, PsL2, PsR2, PsOptions, PsCreate, PsTouchpad, PsBotaoPs,
        ]
    };

    /// Its folder in the kit (`""`: the root, `"selos"` or `"botoes"`) and
    /// its name without the size (`"grupo-jogador"`: the files are
    /// `grupo-jogador-32.png` and `grupo-jogador-64.png`).
    pub const fn file(self) -> (&'static str, &'static str) {
        use Pic::*;
        match self {
            GrupoJogador => ("", "grupo-jogador"),
            GrupoPolicia => ("", "grupo-policia"),
            GrupoVeiculo => ("", "grupo-veiculo"),
            GrupoGerar => ("", "grupo-gerar"),
            GrupoArmas => ("", "grupo-armas"),
            GrupoMundo => ("", "grupo-mundo"),
            GrupoTempo => ("", "grupo-tempo"),
            GrupoLugares => ("", "grupo-lugares"),
            GrupoFavoritos => ("", "grupo-favoritos"),
            GrupoRecentes => ("", "grupo-recentes"),
            GrupoCamera => ("", "grupo-camera"),
            GrupoClima => ("", "grupo-clima"),
            GrupoDificuldade => ("", "grupo-dificuldade"),
            GrupoPersonagem => ("", "grupo-personagem"),
            GrupoTamanho => ("", "grupo-tamanho"),
            GrupoCarros => ("", "grupo-carros"),
            GrupoDiversao => ("", "grupo-diversao"),
            GrupoJanela => ("", "grupo-janela"),
            Busca => ("", "ic-busca"),
            Ok => ("", "ic-ok"),
            Aviso => ("", "ic-aviso"),
            Config => ("", "ic-config"),
            CtlXbox => ("", "ctl-xbox"),
            CtlDualsense => ("", "ctl-dualsense"),
            CtlDualsenseEdge => ("", "ctl-dualsense-edge"),
            CtlDualshock4 => ("", "ctl-dualshock4"),
            CtlSwitchPro => ("", "ctl-switch-pro"),
            CtlGenerico => ("", "ctl-generico"),
            CtlTecladoMouse => ("", "ctl-teclado-mouse"),
            CtlUsb => ("", "ctl-usb"),
            CtlBluetooth => ("", "ctl-bluetooth"),
            Bat0 => ("", "bat-0"),
            Bat25 => ("", "bat-25"),
            Bat50 => ("", "bat-50"),
            Bat75 => ("", "bat-75"),
            Bat100 => ("", "bat-100"),
            BatCarregando => ("", "bat-carregando"),
            BatComFio => ("", "bat-com-fio"),
            BatDesconhecida => ("", "bat-desconhecida"),
            Bat0Aviso => ("", "bat-0-aviso"),
            Bat25Aviso => ("", "bat-25-aviso"),
            SomTocando => ("", "som-controle-tocando"),
            SomMudo => ("", "som-controle-mudo"),
            SomFone => ("", "som-controle-fone"),
            SeloLigado => ("selos", "selo-ligado"),
            SeloEsperando => ("selos", "selo-esperando"),
            SeloIndisponivel => ("selos", "selo-indisponivel"),
            SeloAindaNao => ("selos", "selo-ainda-nao"),
            RiscoSeguro => ("selos", "risco-seguro"),
            RiscoCuidado => ("selos", "risco-cuidado"),
            RiscoExtremo => ("selos", "risco-extremo"),
            PadA => ("botoes", "pad-a"),
            PadB => ("botoes", "pad-b"),
            PadX => ("botoes", "pad-x"),
            PadY => ("botoes", "pad-y"),
            PadLb => ("botoes", "pad-lb"),
            PadRb => ("botoes", "pad-rb"),
            PadLt => ("botoes", "pad-lt"),
            PadRt => ("botoes", "pad-rt"),
            PadMenu => ("botoes", "pad-menu"),
            PadView => ("botoes", "pad-view"),
            PadDpad => ("botoes", "pad-dpad"),
            PadDpadCima => ("botoes", "pad-dpad-cima"),
            PadDpadBaixo => ("botoes", "pad-dpad-baixo"),
            PadDpadEsq => ("botoes", "pad-dpad-esq"),
            PadDpadDir => ("botoes", "pad-dpad-dir"),
            PadAnalogicoEsq => ("botoes", "pad-analogico-esq"),
            PadAnalogicoDir => ("botoes", "pad-analogico-dir"),
            PadAnalogicoClique => ("botoes", "pad-analogico-clique"),
            PadAnalogicoL3 => ("botoes", "pad-analogico-l3"),
            PadAnalogicoR3 => ("botoes", "pad-analogico-r3"),
            PsCruz => ("botoes", "ps-cruz"),
            PsCirculo => ("botoes", "ps-circulo"),
            PsQuadrado => ("botoes", "ps-quadrado"),
            PsTriangulo => ("botoes", "ps-triangulo"),
            PsL1 => ("botoes", "ps-l1"),
            PsR1 => ("botoes", "ps-r1"),
            PsL2 => ("botoes", "ps-l2"),
            PsR2 => ("botoes", "ps-r2"),
            PsOptions => ("botoes", "ps-options"),
            PsCreate => ("botoes", "ps-create"),
            PsTouchpad => ("botoes", "ps-touchpad"),
            PsBotaoPs => ("botoes", "ps-botao-ps"),
        }
    }
}

/// Contract C13: a piece of the hints' line: words, a pad's button (its
/// picture) or a keyboard key (a cap drawn with the words in it; the kit's
/// own drawing where it has one: Del, PgUp, PgDn, Esc, Ctrl, Alt).
#[derive(Debug, Clone, PartialEq)]
pub enum HintPart {
    Text(String),
    Button(Pic),
    Key(String),
}

/// Contract C13: a part of a scroll bar, under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollPart {
    Track,
    Thumb,
}

/// Contract C13 (B5/A7): how low a pad's battery is, for its notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryNotice {
    /// At or under 25%: its charge in percent.
    Low(u8),
    /// At or under 5%.
    Empty,
}

/// Contract C13: tells once that pad `pad`'s battery is low. Nothing yet
/// (A7, §1.3): the screen's one slot (`SCREEN`) holds the menu, the small
/// window or one notice, so a card of its own waits for that slot to be
/// made two; the sender's call stays. `pad` is SDL's slot, from 0: the
/// Controle tab says "Controle {slot + 1}", and so must the notice
/// (`battery.notice`); [`BatteryNotice::Empty`] has no text of its own yet
/// (`battery.notice_empty`, asked of P6).
pub fn battery_notice(pad: usize, power: BatteryNotice) {
    let _ = (pad, power);
}

/// FAVELA (13/12/2026): whose an option or a tab is, by a small mark beside
/// it: drawn in the menu's text colour, see-through, never in a brand's own
/// colour, only so that the player sees at a glance "this is NVIDIA's, this
/// is AMD's". The pictures are in the program ([`MARKS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// DLSS, DLSS 5, Reflex, Reflex 2, NVIDIA's frame generation.
    Nvidia,
    /// FSR, Anti-Lag 2, FSR's frame generation.
    Amd,
    /// The consoles the title runs as (Series S, Series X) and their presets.
    Xbox,
    /// The PS5 Pro's preset, the DualSense.
    PlayStation,
    /// What only a PC has: the window, the output's size, the sync.
    Pc,
    /// FAVELA (14/12): Intel XeSS Super Resolution, XeSS Frame Generation
    /// and Xe Low Latency.
    Intel,
}

/// The marks' pictures, in [`Mark`]'s order: white on clear, 64 by 64.
/// FAVELA (14/12, design 042): our own line drawings on a 24 grid (Codex's
/// design, not the companies' logos), the grid's margin kept; made into
/// pictures by `src/menu/marcas/LEIA.md`.
pub(crate) const MARKS: [&[u8]; 6] = [
    include_bytes!("menu/marcas/marca-nvidia.png"),
    include_bytes!("menu/marcas/marca-amd.png"),
    include_bytes!("menu/marcas/marca-xbox.png"),
    include_bytes!("menu/marcas/marca-ps.png"),
    include_bytes!("menu/marcas/marca-pc.png"),
    include_bytes!("menu/marcas/marca-intel.png"),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub name: String,
    pub icon: Icon,
    /// FAVELA (13/12): the marks of whose options the tab has, drawn after
    /// its name where there is room.
    pub marks: Vec<Mark>,
}

/// One option of the chosen tab.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Line {
    pub label: String,
    pub value: String,
    /// The value shown is being chosen and not set yet.
    pub choosing: bool,
    /// What the option does, and how it stands: shown under the chosen one.
    pub about: String,
    pub status: String,
    /// When a change takes effect.
    pub seal: String,
    pub tone: Tone,
    /// A group's name over the lines below it (the mods' tab): drawn plain,
    /// never chosen.
    pub header: bool,
    /// FAVELA (13/12): whose the option is, drawn after its label.
    pub mark: Option<Mark>,
    /// Contract C13 (F10 art, 17/12): a picture before the label (a group's
    /// on its header, a pad's kind on its line); `None`: none (as before).
    pub lead: Option<Pic>,
    /// Contract C13: pictures between the label and the value, in this
    /// order: state, risk, how a pad is joined, its battery, its speaker.
    /// Named `badges` because `seal` is "when a change takes effect".
    pub badges: Vec<Pic>,
    /// Contract C13 (B3): the value is at its first or its last (no wrap
    /// around): the ‹ or the › is drawn inactive. Both false: as before.
    pub at_first: bool,
    pub at_last: bool,
    /// Contract C13 (final review, 17/12): the value is chosen with ‹ ›
    /// (an option, a mod that picks a value, the small window's settings):
    /// they are drawn on the chosen line and answer the pointer there.
    /// False (an action, a switch, a reading, a group's name): no ‹ ›, and
    /// a click only chooses the line.
    pub steps: bool,
}

/// What the menu shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Screen {
    pub title: String,
    pub tabs: Vec<Tab>,
    pub tab: usize,
    pub lines: Vec<Line>,
    /// The chosen line.
    pub at: usize,
    /// A line above the hints, and its colour.
    pub note: Option<(String, Tone)>,
    pub hints: String,
    /// Contract C8 (F10 input plan, 16/12): a list opened over the chosen
    /// line (M-F4); `None`: none (as before). Not drawn yet.
    pub dropdown: Option<Dropdown>,
    /// Contract C8 (M-F7): the menu's size (0.8 to 1.5) and opacity (0 to
    /// 1); 1.0 each is the menu as before. Applied here (P4): the size
    /// multiplies egui's pixels a point, once, so every measure of the
    /// layout scales with it and is rounded only to pixels (the sender must
    /// not scale anything itself); the opacity multiplies the panel's only,
    /// the text stays. Out of range or not a number: clamped, or 1.0.
    pub ui_scale: f32,
    pub ui_opacity: f32,
    /// Contract C13 (F10 art, 17/12): what is under the pointer and what it
    /// holds pressed (the press is acted on at its release over the same).
    /// `None`: nothing (as before).
    pub hover: Option<Hit>,
    pub pressed: Option<Hit>,
    /// Contract C13 (B4): the hints in pieces, with the pad's buttons and
    /// the keys as pictures; empty: [`Screen::hints`] as before.
    pub hint_parts: Vec<HintPart>,
    /// Contract C13 (B7): reduced motion: no 90 ms transitions.
    pub calm: bool,
}

impl Default for Screen {
    fn default() -> Screen {
        Screen {
            title: String::new(),
            tabs: Vec::new(),
            tab: 0,
            lines: Vec::new(),
            at: 0,
            note: None,
            hints: String::new(),
            dropdown: None,
            ui_scale: 1.0,
            ui_opacity: 1.0,
            hover: None,
            pressed: None,
            hint_parts: Vec::new(),
            calm: false,
        }
    }
}

/// Contract C8: a list of every value of the chosen line, opened over it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Dropdown {
    pub items: Vec<String>,
    /// The value marked in the list.
    pub chosen: usize,
    /// The first item shown (the list scrolls).
    pub first: usize,
    /// Contract C13 (B6): what was typed to jump in the list (cleared after
    /// 900 ms by the sender); empty: nothing.
    pub prefix: String,
}

/// The notice that the menu is there ([`hint`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Hint {
    /// What the key has written on it.
    key: String,
    says: String,
    about: String,
    /// 0 to 1.
    opacity: f32,
}

/// The small window of mods (FAVELA 2026-12-13, `larp_hle::settings`'s
/// `compact`): a narrow panel at a side of the screen, over the game while
/// it is played.
#[derive(Debug, Clone, PartialEq)]
pub struct Compact {
    pub title: String,
    /// What is typed to look for, and how many of how many match.
    pub search: String,
    pub count: String,
    pub lines: Vec<CompactLine>,
    /// The chosen line (with none chosen while the game has the input).
    pub at: usize,
    /// At the right side (else the left).
    pub right: bool,
    /// The window takes the input now (else the game has it).
    pub focused: bool,
    /// The keys, and what the last mod did.
    pub footer: String,
    pub status: Option<(String, Tone)>,
    /// Contract C8 (F10 input plan, 16/12; M-J3, idea from Kelvaroq
    /// (GPL-3), reimplemented): the window's size (1.0 as before), opacity
    /// (1.0 as before) and place on its side. Applied here (P4): the size
    /// multiplies egui's pixels a point, once (0.8 to 1.5; the sender must
    /// not scale anything itself); the opacity multiplies the window's
    /// glass, the text stays; the place moves it along its side.
    pub scale: f32,
    pub opacity: f32,
    pub place: Place,
    /// Contract C13 (F10 art, 17/12): what is under the pointer and what it
    /// holds pressed; `None`: nothing (as before).
    pub hover: Option<CompactHit>,
    pub pressed: Option<CompactHit>,
    /// Contract C13 (B4): the footer in pieces; empty: [`Compact::footer`].
    pub footer_parts: Vec<HintPart>,
    /// Contract C13: a list of every value of the chosen line, over it.
    pub dropdown: Option<Dropdown>,
    /// Contract C13 (B7): reduced motion.
    pub calm: bool,
}

impl Default for Compact {
    fn default() -> Compact {
        Compact {
            title: String::new(),
            search: String::new(),
            count: String::new(),
            lines: Vec::new(),
            at: 0,
            right: false,
            focused: false,
            footer: String::new(),
            status: None,
            scale: 1.0,
            opacity: 1.0,
            place: Place::default(),
            hover: None,
            pressed: None,
            footer_parts: Vec::new(),
            dropdown: None,
            calm: false,
        }
    }
}

/// Contract C8: where on its side ([`Compact::right`]) the small window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// Under the game's notices, down to above the bottom third (as before).
    #[default]
    Side,
    /// At the top of its side.
    Top,
    /// In the middle of its side.
    Middle,
}

/// Contract C5 (F10 input plan, 16/12; M-F2, idea from Kelvaroq (GPL-3),
/// reimplemented): what of the F10 menu is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// A tab, by its place.
    Tab(usize),
    /// A line, by its place in [`Screen::lines`].
    Row(usize),
    /// The ‹ or the › of a line's value.
    StepLeft(usize),
    StepRight(usize),
    /// An item of the open [`Dropdown`].
    List(usize),
    /// Contract C13: the list's scroll bar, and the open dropdown's.
    Scroll(ScrollPart),
    ListScroll(ScrollPart),
}

/// Contract C5: what of the small window is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompactHit {
    /// A line, by its place in [`Compact::lines`].
    Row(usize),
    /// The search field.
    Search,
    /// Outside the window.
    Outside,
    /// Contract C13: the ‹ or the › of a line's value, the scroll bar and
    /// an item of the open [`Compact::dropdown`].
    StepLeft(usize),
    StepRight(usize),
    Scroll(ScrollPart),
    List(usize),
}

/// Where each thing of the menu or the small window drawn last went, the
/// picture's size (pixels) it was laid out for and the number of the
/// screen drawn (`SCREEN`'s): `hit()` and `compact_hit()` answer from it
/// (F10 art, item A).
static LAID: Mutex<Option<(layout::Laid, (u32, u32), u64)>> = Mutex::new(None);

/// The number of the first screen shown with what is shown now (its tab,
/// lines, filter, chosen line...; the pointer's light and press do not
/// count): a layout drawn from an older one is stale (final review,
/// 17/12: a click right after a key moved the list, or right after the
/// menu opened again, answered from the old drawing).
static CONTENT_FROM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Keeps the layout of a frame drawn from screen `number` on a picture of
/// `size` pixels.
pub(crate) fn remember(laid: Option<layout::Laid>, size: (u32, u32), number: u64) {
    if let Some(laid) = laid {
        *LAID.lock().unwrap_or_else(|e| e.into_inner()) = Some((laid, size, number));
    }
}

/// Whether `a` and `b` show the same, but for the pointer's light and press.
fn same_content(a: &Shown, b: &Shown) -> bool {
    match (a, b) {
        (Shown::Menu(a), Shown::Menu(b)) => *a == Screen { hover: a.hover, pressed: a.pressed, ..b.clone() },
        (Shown::Compact(a), Shown::Compact(b)) => *a == Compact { hover: a.hover, pressed: a.pressed, ..b.clone() },
        _ => a == b,
    }
}

/// Whether a layout drawn from screen `number` still answers for what is shown.
fn fresh(number: u64) -> bool {
    number >= CONTENT_FROM.load(std::sync::atomic::Ordering::Relaxed)
}

/// A place given in fractions of the client area, in points of a layout
/// for `size` pixels at `scale` pixels a point (the back buffer is the
/// client area, stretched if need be).
fn point_of(x: f32, y: f32, size: (u32, u32), scale: f32) -> Option<egui::Pos2> {
    (x.is_finite() && y.is_finite() && scale > 0.0).then(|| egui::pos2(x * size.0 as f32 / scale, y * size.1 as f32 / scale))
}

/// What is shown now: the menu (`Some(true)`), the small window (`Some(false)`).
fn shown_kind() -> Option<bool> {
    match SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        Some((_, Shown::Menu(_))) => Some(true),
        Some((_, Shown::Compact(_))) => Some(false),
        _ => None,
    }
}

/// Contract C5: what of the F10 menu shown last is at `x`, `y` (fractions
/// of the window's client area, 0 to 1), from the rectangles of the last
/// frame drawn (§4.6: the open list, the ‹ ›, the scroll bar, the lines,
/// the tabs). None while the menu is not shown or not drawn yet.
pub fn hit(x: f32, y: f32) -> Option<Hit> {
    if shown_kind() != Some(true) {
        return None;
    }
    let laid = LAID.lock().unwrap_or_else(|e| e.into_inner());
    let Some((layout::Laid::Menu(l), size, number)) = laid.as_ref() else { return None };
    if !fresh(*number) {
        return None;
    }
    l.hit(point_of(x, y, *size, l.scale)?)
}

/// Contract C5: what of the small window shown last is at `x`, `y`
/// (fractions of the client area); `Outside` past it.
pub fn compact_hit(x: f32, y: f32) -> Option<CompactHit> {
    if shown_kind() != Some(false) {
        return None;
    }
    let laid = LAID.lock().unwrap_or_else(|e| e.into_inner());
    let Some((layout::Laid::Compact(l), size, number)) = laid.as_ref() else { return None };
    if !fresh(*number) {
        return None;
    }
    l.hit(point_of(x, y, *size, l.scale)?)
}

/// A line of the small window: a mod, its value, its colour; or a group's name.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CompactLine {
    pub label: String,
    pub value: String,
    pub tone: Tone,
    pub header: bool,
    /// Contract C13: as [`Line`]'s.
    pub lead: Option<Pic>,
    pub badges: Vec<Pic>,
    pub at_first: bool,
    pub at_last: bool,
    pub steps: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Shown {
    Menu(Screen),
    Hint(Hint),
    Toast(Toast),
    Compact(Compact),
}

/// The notice of an achievement unlocked ([`toast`]): a round badge, a line
/// that says so and the achievement's name, low in the middle.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Toast {
    says: String,
    title: String,
    /// 0 to 1, its coming and its going.
    opacity: f32,
}

/// What is shown and its number, one more at each change. Held while the
/// overlay is told, which never takes it with a lock of its own.
static SCREEN: Mutex<Option<(u64, Shown)>> = Mutex::new(None);
static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Shows the small window `compact` from the next present on, unless the
/// menu is shown (it is never covered).
pub fn show_compact(compact: Compact) {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(slot.as_ref(), Some((_, Shown::Menu(_)))) {
        return;
    }
    let panel = plain_compact(&compact);
    put(&mut slot, Shown::Compact(compact), panel);
}

/// The small window taken away, if it is what is shown.
pub fn hide_compact() {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(slot.as_ref(), Some((_, Shown::Compact(_)))) {
        crate::overlay::hide();
        *slot = None;
    }
}

/// The small window as one of the layer's plain panels (where the look cannot be drawn).
fn plain_compact(c: &Compact) -> Panel {
    let span = |column: u16, text: &str, tone: Tone| Span { column, text: text.to_owned(), tone };
    let row = |band: Band, spans: Vec<Span>| Row { band, spans };
    let mut rows = vec![row(Band::Title, vec![span(1, &c.title, Tone::Heading), span(28, &c.count, Tone::Dim)])];
    rows.push(row(Band::Plain, vec![span(1, &format!("> {}", c.search), Tone::Value)]));
    let top = (c.at + 1).saturating_sub(PLAIN_LINES);
    for slot in 0..PLAIN_LINES {
        let spans = c.lines.get(top + slot).map_or_else(Vec::new, |line| {
            if line.header {
                return vec![span(1, &line.label, Tone::Heading)];
            }
            vec![span(2, &line.label, Tone::Text), span(30, &line.value, line.tone)]
        });
        rows.push(row(if c.focused && top + slot == c.at { Band::Selected } else { Band::Plain }, spans));
    }
    rows.push(row(Band::Rule, Vec::new()));
    if let Some((status, tone)) = &c.status {
        rows.push(row(Band::Plain, vec![span(1, status, *tone)]));
    }
    rows.push(row(Band::Plain, vec![span(1, &c.footer, Tone::Dim)]));
    Panel { columns: 44, rows }
}

/// Shows `screen` from the next present on, in place of the one shown.
pub fn show(screen: Screen) {
    // FAVELA's "the engine's menu" achievement, told once a run.
    static TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !TOLD.swap(true, std::sync::atomic::Ordering::Relaxed) {
        crate::achievements::note(crate::achievements::Note::MenuOpened);
    }
    let panel = plain(&screen);
    put(&mut SCREEN.lock().unwrap_or_else(|e| e.into_inner()), Shown::Menu(screen), panel);
}

fn put(slot: &mut Option<(u64, Shown)>, shown: Shown, panel: Panel) -> u64 {
    let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if !slot.as_ref().is_some_and(|(_, was)| same_content(was, &shown)) {
        CONTENT_FROM.store(number, std::sync::atomic::Ordering::Relaxed);
    }
    *slot = Some((number, shown));
    crate::overlay::show(panel);
    number
}

/// The picture in the PNG file at `path`: its size and its pixels, RGBA with
/// the alpha multiplied in.
pub(crate) fn picture(path: &std::path::Path) -> Option<((u32, u32), Vec<u8>)> {
    look::file(path).and_then(look::png).map(|p| (p.size, p.rgba))
}

/// Shows no menu from the next present on.
pub fn hide() {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    crate::overlay::hide();
    *slot = None;
}

/// The notice, once a run, that F10 opens the menu: when the game is first seen
/// with its input, for a few seconds, and gone at once if the menu is opened.
/// `LARP_MENU_HINT=0` leaves it out.
pub(crate) mod hint {
    use std::time::Duration;

    use super::{Hint, Panel, Row, SCREEN, Shown, Span, Tone, put};

    const AFTER: Duration = Duration::from_millis(1200);
    const STAYS: Duration = Duration::from_secs(8);
    /// The steps of its coming and of its going, and the time of each.
    const STEPS: u32 = 10;
    const STEP: Duration = Duration::from_millis(33);

    /// The notice at `opacity`, in place of `before` (its number; `None`: of
    /// nothing). None if something else is shown: the menu is never covered.
    pub(super) fn step(before: Option<u64>, opacity: f32) -> Option<u64> {
        use larp_core::i18n::text;
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().map(|s| s.0) != before {
            return None;
        }
        let hint = Hint { key: "F10".into(), says: text("hint.menu").into(), about: text("hint.menu_about").into(), opacity };
        let line = format!("{}: {}", hint.key, hint.says);
        let columns = larp_core::i18n::display_width(&line) as u16 + 2;
        let row = Row { band: super::Band::Plain, spans: vec![Span { column: 1, text: line, tone: Tone::Text }] };
        Some(put(&mut slot, Shown::Hint(hint), Panel { columns, rows: vec![row] }))
    }

    /// Takes it away if it is still what is shown.
    pub(super) fn end(number: u64) {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| s.0 == number) {
            crate::overlay::hide();
            *slot = None;
        }
    }

    fn run() -> Option<()> {
        // The game is seen first.
        while crate::splash::seen() || crate::splash::up() {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(AFTER);
        let mut number = None;
        for i in 1..=STEPS {
            number = Some(step(number, i as f32 / STEPS as f32)?);
            std::thread::sleep(STEP);
        }
        std::thread::sleep(STAYS);
        for i in (1..STEPS).rev() {
            number = Some(step(number, i as f32 / STEPS as f32)?);
            std::thread::sleep(STEP);
        }
        end(number?);
        Some(())
    }

    /// The notice is no longer shown at the start of a run (the menu is the
    /// mods' now, and the pad opens it); `LARP_MENU_HINT=1` shows it as before.
    pub(crate) fn start() {
        if !std::env::var_os("LARP_MENU_HINT").is_some_and(|v| v == "1") {
            return;
        }
        let _ = std::thread::Builder::new().name("larp-menu-hint".into()).spawn(run);
    }
}

/// The notices of achievements unlocked, one after another, drawn by the
/// engine as the menu's key notice is: in after the menu is closed and the
/// game is shown, never over the menu (one shown when the menu opens goes
/// back to the queue's front and comes again). Our own look: no picture or
/// sound of the platform's. `LARP_ACHIEVEMENT_NOTICE=0` leaves them out.
pub mod toast {
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::{Panel, Row, SCREEN, Shown, Span, Toast, Tone, put};

    const STAYS: Duration = Duration::from_secs(5);
    const BETWEEN: Duration = Duration::from_millis(600);
    const STEPS: u32 = 12;
    const STEP: Duration = Duration::from_millis(30);
    /// The most waiting: past it the oldest is dropped.
    const MOST: usize = 32;

    static QUEUE: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
    static RUNNING: AtomicBool = AtomicBool::new(false);

    /// Tells `title` as unlocked, after those before it.
    pub fn push(title: String) {
        if std::env::var_os("LARP_ACHIEVEMENT_NOTICE").is_some_and(|v| v == "0") {
            return;
        }
        {
            let mut queue = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            if queue.len() >= MOST {
                queue.pop_front();
            }
            queue.push_back(title);
        }
        if !RUNNING.swap(true, Ordering::AcqRel) {
            let spawned = std::thread::Builder::new().name("favela-achievement-notice".into()).spawn(run);
            if spawned.is_err() {
                RUNNING.store(false, Ordering::Release);
            }
        }
    }

    /// The notice of `title` at `opacity`, in place of `before` (its number;
    /// `None`: of nothing). None if something else is shown.
    pub(crate) fn step(before: Option<u64>, title: &str, opacity: f32) -> Option<u64> {
        use larp_core::i18n::text;
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().map(|s| s.0) != before {
            return None;
        }
        let says = text("achievement.unlocked").to_owned();
        let line = format!("{says}: {title}");
        let columns = larp_core::i18n::display_width(&line) as u16 + 2;
        let row = Row { band: super::Band::Plain, spans: vec![Span { column: 1, text: line, tone: Tone::Text }] };
        let toast = Toast { says, title: title.to_owned(), opacity };
        Some(put(&mut slot, Shown::Toast(toast), Panel { columns, rows: vec![row] }))
    }

    fn end(number: u64) {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| s.0 == number) {
            crate::overlay::hide();
            *slot = None;
        }
    }

    /// Whether a notice may come in: the game shown and nothing else on it.
    fn free() -> bool {
        !crate::splash::seen() && !crate::splash::up() && SCREEN.lock().unwrap_or_else(|e| e.into_inner()).is_none()
    }

    /// Shows `title` whole; false if something else came in its way.
    fn tell(title: &str) -> bool {
        let mut number = None;
        for i in 1..=STEPS {
            match step(number, title, i as f32 / STEPS as f32) {
                Some(n) => number = Some(n),
                None => return false,
            }
            std::thread::sleep(STEP);
        }
        std::thread::sleep(STAYS);
        for i in (1..STEPS).rev() {
            match step(number, title, i as f32 / STEPS as f32) {
                Some(n) => number = Some(n),
                None => return true,
            }
            std::thread::sleep(STEP);
        }
        if let Some(n) = number {
            end(n);
        }
        true
    }

    fn run() {
        loop {
            let next = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            let Some(title) = next else {
                RUNNING.store(false, Ordering::Release);
                // One pushed in between starts no runner of its own: take it.
                if QUEUE.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || RUNNING.swap(true, Ordering::AcqRel) {
                    return;
                }
                continue;
            };
            while !free() {
                std::thread::sleep(Duration::from_millis(200));
            }
            if !tell(&title) {
                // The menu came in its way: again, first, once it is closed.
                QUEUE.lock().unwrap_or_else(|e| e.into_inner()).push_front(title);
            }
            std::thread::sleep(BETWEEN);
        }
    }
}

/// Lines a plain panel shows at once.
const PLAIN_LINES: usize = 16;

/// The screen as one of the layer's plain panels.
fn plain(screen: &Screen) -> Panel {
    let span = |column: u16, text: &str, tone: Tone| Span { column, text: text.to_owned(), tone };
    let row = |band: Band, spans: Vec<Span>| Row { band, spans };
    let tab = screen.tabs.get(screen.tab).map_or("", |t| t.name.as_str());
    let head = format!("< {tab} >  {}/{}", screen.tab + 1, screen.tabs.len());
    let mut rows = vec![row(Band::Title, vec![span(1, &screen.title, Tone::Heading), span(40, &head, Tone::Value)])];
    let top = (screen.at + 1).saturating_sub(PLAIN_LINES);
    for slot in 0..PLAIN_LINES {
        let spans = screen.lines.get(top + slot).map_or_else(Vec::new, |line| {
            if line.header {
                return vec![span(1, &line.label, Tone::Heading)];
            }
            let value = if line.choosing { format!("< {} >", line.value) } else { line.value.clone() };
            vec![span(2, &line.label, Tone::Text), span(42, &value, Tone::Value), span(68, &line.seal, line.tone)]
        });
        rows.push(row(if top + slot == screen.at { Band::Selected } else { Band::Plain }, spans));
    }
    rows.push(row(Band::Rule, Vec::new()));
    if let Some(line) = screen.lines.get(screen.at) {
        rows.push(row(Band::Plain, vec![span(1, &line.about, Tone::Text)]));
        rows.push(row(Band::Plain, vec![span(1, &line.status, Tone::Dim)]));
    }
    if let Some((note, tone)) = &screen.note {
        rows.push(row(Band::Plain, vec![span(1, note, *tone)]));
    }
    rows.push(row(Band::Plain, vec![span(1, &screen.hints, Tone::Dim)]));
    Panel { columns: 96, rows }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// One test at a time has the shown screen.
    static ONE: Mutex<()> = Mutex::new(());

    /// Final review (17/12): a layout answers only for the content it was
    /// drawn from: the pointer's light keeps it; a line chosen anew, or the
    /// menu opened again, does not.
    #[test]
    fn a_layout_drawn_before_a_change_answers_nothing() {
        use std::sync::atomic::Ordering::Relaxed;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        let mut s = screen(4, 1);
        show(s.clone());
        let first = NUMBER.load(Relaxed);
        assert!(fresh(first));
        s.hover = Some(Hit::Row(2));
        show(s.clone());
        s.pressed = Some(Hit::Row(2));
        show(s.clone());
        assert!(fresh(first), "the pointer's light and press keep the layout");
        s.at = 2;
        show(s.clone());
        assert!(!fresh(first), "a line chosen anew");
        let second = NUMBER.load(Relaxed);
        assert!(fresh(second));
        hide();
        show(s);
        assert!(!fresh(second), "the menu opened again");
        hide();
    }

    #[test]
    fn the_notice_never_covers_the_menu_nor_comes_back_over_it() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        let first = hint::step(None, 0.5).unwrap();
        let second = hint::step(Some(first), 1.0).unwrap();
        assert!(hint::step(Some(first), 1.0).is_none());
        show(screen(3, 1));
        assert!(hint::step(Some(second), 0.5).is_none());
        assert!(hint::step(None, 0.5).is_none());
        hint::end(second);
        assert!(matches!(&*SCREEN.lock().unwrap(), Some((_, Shown::Menu(_)))));
        hide();
        assert!(hint::step(Some(second), 0.5).is_none());
    }

    /// A screen of `n` lines with the cursor at `at`.
    pub(crate) fn compact(right: bool) -> Compact {
        let line = |label: &str, value: &str, tone: Tone, header: bool| CompactLine {
            label: label.into(),
            value: value.into(),
            tone,
            header,
            ..Default::default()
        };
        Compact {
            title: "FAVELA · Mods".into(),
            search: "car".into(),
            count: "7 / 59".into(),
            lines: vec![
                line("★ Favoritos", "", Tone::Heading, true),
                line("Carro indestrutível", "Desligado", Tone::Now, false),
                line("Consertar o veículo", "fazer", Tone::Now, false),
                line("Veículo", "‹ banshee ›", Tone::Now, false),
                line("Trocar o carro", "‹ rhino ›", Tone::Now, false),
                line("Carro sem gravidade", "Ligado", Tone::Now, false),
                line("Pulo do carro", "fazer", Tone::Now, false),
                line("Desvirar o carro", "fazer", Tone::Now, false),
            ],
            at: 2,
            right,
            focused: true,
            footer: "F4 fecha · Esc volta ao jogo · ↑↓ ←→ Enter".into(),
            status: Some(("✓ Consertar o veículo: feito".into(), Tone::Now)),
            scale: 1.0,
            opacity: 1.0,
            place: Place::Side,
            ..Default::default()
        }
    }

    #[test]
    fn the_small_window_never_covers_the_menu() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        show_compact(compact(false));
        assert!(matches!(SCREEN.lock().unwrap().as_ref(), Some((_, Shown::Compact(_)))));
        show(screen(3, 1));
        show_compact(compact(true));
        assert!(matches!(SCREEN.lock().unwrap().as_ref(), Some((_, Shown::Menu(_)))), "the menu stays");
        hide_compact();
        assert!(SCREEN.lock().unwrap().is_some(), "hiding the window leaves the menu");
        hide();
        show_compact(compact(true));
        hide_compact();
        assert!(SCREEN.lock().unwrap().is_none());
        assert!(plain_compact(&compact(false)).rows.len() > PLAIN_LINES);
    }

    pub(crate) fn screen(n: usize, at: usize) -> Screen {
        let line = |i: usize| Line {
            label: format!("Geração de quadros {i}"),
            value: "qualidade".into(),
            choosing: i == at,
            steps: true,
            about: "Quadros criados entre os do jogo: 2x, 3x ou 4x. Precisa do DLSS ou do FSR ligado.".into(),
            status: "DLSS funcionando.".into(),
            seal: "na hora".into(),
            tone: Tone::Now,
            header: false,
            mark: None,
            ..Default::default()
        };
        Screen {
            title: "Ajustes no jogo".into(),
            tabs: [
                ("Mods", Icon::Mods),
                ("Controle", Icon::Controle),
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
            ]
            .map(|(name, icon)| Tab { name: name.into(), icon, marks: Vec::new() })
            .into(),
            tab: 3,
            lines: (0..n).map(line).collect(),
            at,
            note: Some(("Reiniciar agora? F12 ou △ de novo confirma.".into(), Tone::Later)),
            hints: "↑↓ mover    ←→ mudar    F12 ou △ reiniciar    Esc ou ○ fechar".into(),
            dropdown: None,
            ui_scale: 1.0,
            ui_opacity: 1.0,
            ..Default::default()
        }
    }

    /// The tab of the mods, as the menu opens: some on, some waiting.
    pub(crate) fn mods_screen() -> Screen {
        let line = |label: &str, value: &str, about: &str, status: &str, tone: Tone| Line {
            label: label.into(),
            value: value.into(),
            choosing: false,
            about: about.into(),
            status: status.into(),
            seal: String::new(),
            tone,
            header: false,
            mark: None,
            ..Default::default()
        };
        let ready = "Pronto.";
        let mut s = screen(0, 1);
        s.title = "Mods do modo história".into();
        s.tab = 0;
        s.lines = vec![
            line("Curar", "fazer", "Devolve toda a vida ao personagem.", ready, Tone::Now),
            line("Invencível", "ligado", "Tiros, fogo, explosões e quedas não tiram vida. Mortes de roteiro ainda valem.", ready, Tone::Now),
            line("Munição infinita", "ligado", "A arma não gasta balas nem pede recarga.", ready, Tone::Now),
            line("Fôlego infinito", "desligado", "Correr e nadar não cansam.", ready, Tone::Now),
            line("Corrida rápida", "desligado", "O personagem corre uma vez e meia mais rápido.", ready, Tone::Now),
            line("Limpar procurado", "fazer", "Tira todas as estrelas agora.", ready, Tone::Now),
            line("Nunca procurado", "desligado", "A polícia não ganha estrelas. Uma missão pode ligar de novo.", ready, Tone::Now),
            line("Avançar a hora", "fazer", "Passa para a manhã, o meio-dia, o entardecer ou a meia-noite.", ready, Tone::Now),
            line("Câmera lenta", "desligado", "O mundo anda a um terço da velocidade.", ready, Tone::Now),
            line("Consertar o veículo", "fazer", "Conserta e limpa o veículo em que você está.", "Este jogo não é a versão 1.0.2.1: função desligada.", Tone::Fixed),
            line("Próximo clima", "fazer", "Passa para o próximo tipo de clima e o mantém. Pode atrapalhar uma missão em andamento.", ready, Tone::Now),
            line("Clima natural", "fazer", "Solta o clima preso: o ciclo do próprio jogo volta a valer.", ready, Tone::Now),
            line("Sem trânsito", "desligado", "Não entram carros novos nas ruas. Pode atrapalhar uma missão que precise de trânsito.", ready, Tone::Now),
            line("Limpar a área", "fazer", "Tira até 30 carros e 10 pessoas a até 60 m. Pode atrapalhar uma missão em andamento.", ready, Tone::Now),
            line("Gerar veículo", "fazer", "Põe um veículo à sua frente, um modelo diferente a cada aperto.", ready, Tone::Now),
            line("Dar armas", "fazer", "Dá um conjunto de armas com munição. Elas ficam no save.", ready, Tone::Now),
            line("Ir ao marcador", "fazer", "Leva você, a pé, até o marcador do mapa. Pode fazer falhar uma missão.", ready, Tone::Now),
            line("Pular a cena", "fazer", "Pula a cena que está passando, só onde o próprio jogo deixa pular.", ready, Tone::Now),
        ];
        // (a group's name on top, as the tab has them)
        s.lines.insert(0, Line { header: true, ..line("★ Favoritos", "", "", "", Tone::Heading) });
        s.at = 2;
        s.note = None;
        s.hints = "↑↓ mover    ✕ ligar ou fazer    □ desligar tudo    L1/R1 aba    ○ fechar".into();
        s
    }

    /// The NVIDIA e DLSS tab with the marks of whose each option is (13/12):
    /// with DLSS, or with FSR (the mode, the sharpening and frame generation
    /// follow the upscaler and the generator).
    pub(crate) fn marks_screen(fsr: bool) -> Screen {
        let up = if fsr { Mark::Amd } else { Mark::Nvidia };
        let line = |label: &str, value: &str, mark: Option<Mark>| Line {
            label: label.into(),
            value: value.into(),
            choosing: false,
            about: String::new(),
            status: String::new(),
            seal: "na hora".into(),
            tone: Tone::Now,
            header: false,
            mark,
            ..Default::default()
        };
        let mut s = screen(0, 0);
        s.title = "Ajustes no jogo".into();
        for (tab, marks) in s.tabs.iter_mut().zip([
            vec![],
            vec![Mark::PlayStation, Mark::Xbox],
            vec![],
            vec![Mark::Nvidia, Mark::Amd],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![Mark::Xbox],
            vec![Mark::Pc],
        ]) {
            tab.marks = marks;
        }
        s.tab = 3;
        s.lines = vec![
            line("Ampliação da imagem", if fsr { "FSR" } else { "DLSS" }, Some(up)),
            line("Modo do DLSS / FSR", "qualidade", Some(up)),
            line("Nitidez", "desligada", Some(up)),
            line("Geração de quadros", "2x", Some(up)),
            line("Gerador de quadros", if fsr { "FSR" } else { "DLSS" }, Some(up)),
            line("DLSS 5", "desligado", Some(Mark::Nvidia)),
            line("NVIDIA Reflex", "ligado + turbo", Some(Mark::Nvidia)),
            line("Reflex 2 (Frame Warp)", "desligado", Some(Mark::Nvidia)),
            line("AMD Anti-Lag 2", "desligado", Some(Mark::Amd)),
            line("Console", "Xbox Series X", Some(Mark::Xbox)),
            line("Modo de tela", "sem borda", Some(Mark::Pc)),
            line("Exposição", "0,0 EV", None),
        ];
        s.at = 1;
        s.note = None;
        s.hints = "↑↓ mover    ←→ mudar (aplica sozinho)    L1/R1 aba    ○ fechar".into();
        s
    }

    /// The Imagem tab with the graphics preset on top (13/12), as the F10 menu
    /// has it: the launcher's names and the marks of the presets.
    pub(crate) fn preset_screen() -> Screen {
        let mut s = marks_screen(false);
        let line = |label: &str, value: &str, mark: Option<Mark>, seal: &str| Line {
            label: label.into(),
            value: value.into(),
            choosing: false,
            about: String::new(),
            status: String::new(),
            seal: seal.into(),
            tone: Tone::Now,
            header: false,
            mark,
            ..Default::default()
        };
        s.tab = 4;
        s.lines = vec![
            Line {
                about: "Xbox 360, Xbox One, Xbox Series S, Xbox Series X Médio, Xbox Series X Alto, PS5 Pro ou PC. Muda as opções de qualidade de uma vez; Personalizado quando alguma não bate.".into(),
                tone: Tone::Later,
                ..line("Predefinição gráfica", "Xbox Series X Alto", Some(Mark::Xbox), "na hora, refaz a imagem")
            },
            line("Exposição", "0,0 EV", None, "na hora"),
            line("Gama", "padrão", None, "na hora"),
            line("Escala de render (do jogo)", "padrão", None, "na hora, refaz a imagem"),
            line("Antisserrilhado temporal", "padrão", None, "na hora, refaz a imagem"),
            line("Desfoque de movimento", "padrão", None, "na hora, refaz a imagem"),
        ];
        s.at = 0;
        s
    }

    /// Contract C13: every picture of the kit in its place once, by its
    /// folder and its name without the size.
    #[test]
    fn every_pic_is_in_its_place_once() {
        let mut seen = std::collections::HashSet::new();
        for (at, pic) in Pic::ALL.into_iter().enumerate() {
            assert_eq!(pic as usize, at, "{pic:?}");
            let (folder, name) = pic.file();
            assert!(["", "selos", "botoes"].contains(&folder), "{pic:?}");
            assert!(!name.is_empty() && !name.ends_with("-32") && !name.ends_with("-64") && !name.contains('.'), "{pic:?}");
            assert!(seen.insert((folder, name)), "{pic:?} twice");
        }
        // (Codex's second F10 delivery: the extreme groups.)
        assert_eq!(Pic::GrupoPersonagem.file(), ("", "grupo-personagem"));
        assert_eq!(Pic::GrupoJanela.file(), ("", "grupo-janela"));
        assert_eq!(Pic::PsBotaoPs.file(), ("botoes", "ps-botao-ps"));
    }

    /// Contract C13: the new fields' defaults are the menu as before.
    #[test]
    fn c13_defaults_change_nothing() {
        let (s, c) = (Screen::default(), Compact::default());
        assert_eq!((s.ui_scale, s.ui_opacity, c.scale, c.opacity), (1.0, 1.0, 1.0, 1.0));
        assert!(s.hover.is_none() && s.pressed.is_none() && s.hint_parts.is_empty() && !s.calm && s.dropdown.is_none());
        assert!(c.hover.is_none() && c.pressed.is_none() && c.footer_parts.is_empty() && c.dropdown.is_none() && !c.calm);
        assert_eq!(c.place, Place::Side);
        let (l, cl) = (Line::default(), CompactLine::default());
        assert!(l.lead.is_none() && l.badges.is_empty() && !l.at_first && !l.at_last && l.tone == Tone::Text);
        assert!(cl.lead.is_none() && cl.badges.is_empty() && !cl.at_first && !cl.at_last);
        assert!(Dropdown::default().prefix.is_empty());
        battery_notice(0, BatteryNotice::Low(25));
        battery_notice(1, BatteryNotice::Empty);
    }

    #[test]
    fn every_mark_is_a_white_picture_64_square() {
        for (at, bytes) in MARKS.iter().enumerate() {
            let p = look::png(bytes.to_vec()).unwrap_or_else(|| panic!("mark {at} is a picture"));
            // (14/12, design 042: square, the 24 grid's margin in the picture.)
            assert_eq!(p.size, (64, 64), "mark {at}");
            // White (premultiplied: each colour the alpha, but for the rounding of the edges) where it is drawn.
            assert!(p.rgba.chunks_exact(4).all(|px| px[..3].iter().all(|c| c.abs_diff(px[3]) <= 3)), "mark {at} is not white");
            assert!(p.rgba.chunks_exact(4).any(|px| px[3] == 255) && p.rgba.chunks_exact(4).any(|px| px[3] == 0), "mark {at}");
        }
    }

    #[test]
    fn the_plain_panel_keeps_the_chosen_line_in_sight() {
        for at in [0, 3, PLAIN_LINES, 39] {
            let panel = plain(&screen(40, at));
            let chosen: Vec<_> = panel.rows.iter().filter(|r| r.band == Band::Selected).collect();
            assert_eq!(chosen.len(), 1);
            assert_eq!(chosen[0].spans[0].text, format!("Geração de quadros {at}"));
        }
        // A tab with nothing in it is a panel all the same.
        assert!(!plain(&Screen { lines: Vec::new(), at: 0, ..screen(0, 0) }).rows.is_empty());
    }
}
