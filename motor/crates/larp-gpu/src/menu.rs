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
pub mod desenho;
pub mod fotos;
mod jpeg;
pub(crate) mod notice_art;
#[cfg(test)]
mod render_check;
#[cfg(any(test, feature = "render-check"))]
pub mod retrato;
mod slide;
pub mod teclado;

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
    /// FAVELA (20/12): the pages made of the others' options: what the
    /// player changed, the search, and the options still being measured.
    Home,
    Search,
    Experiments,
    /// FAVELA (22/12): the player's own pad, drawn, its buttons changed one by one (the Controle tab
    /// has [`Icon::Controle`]). The kit's plain pad, which is also a line's [`Pic::CtlGenerico`].
    MyPad,
}

/// The icons' files without their size, in [`Icon`]'s order: the kit has
/// each at 32 and 64 pixels (`ic-mods-32.png`, `ic-mods-64.png`; F10 art,
/// item A: the one drawn is chosen by its size in pixels). One the folder
/// does not have is looked for under its stand-in's name ([`ICON_STAND_IN`]).
pub(crate) const ICONS: [&str; 22] = [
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
    "ic-config",
    "ic-busca",
    "ic-aviso",
    "ctl-generico",
];

/// The kit's file drawn for an icon whose own file is not there (a
/// `menu-arte` folder copied before the kit had it, §4.1): the Controle and
/// Mecânicas tabs' came with Codex's first F10 delivery, the water's with
/// the second; until then the pictures drawn before. C13's tabs fall back
/// to the mods' (Mods extremos, Online), the speed's (Rede) and the gauges'
/// (the keyboard and mouse, sound and keys pages), all in the oldest folder.
pub(crate) const ICON_STAND_IN: [(Icon, &str); 13] = [
    (Icon::Controle, "ic-medidores"),
    (Icon::Mechanics, "ic-motores"),
    (Icon::Water, "ic-mods"),
    (Icon::Extreme, "ic-mods"),
    (Icon::Online, "ic-mods"),
    (Icon::Rede, "ic-desempenho"),
    (Icon::KeyboardMouse, "ic-medidores"),
    (Icon::Som, "ic-medidores"),
    (Icon::Teclas, "ic-medidores"),
    (Icon::Home, "ic-medidores"),
    (Icon::Search, "ic-medidores"),
    (Icon::Experiments, "ic-desempenho"),
    (Icon::MyPad, "ic-medidores"),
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
    // The virtual keyboard's own keys (folder `teclado`).
    TecladoAcentos,
    TecladoApagar,
    TecladoEspaco,
    TecladoPronto,
    // 22/12: leaving the game (F10's first page).
    SairJogo,
}

impl Pic {
    /// Every picture, in its order (`Pic::ALL[p as usize] == p`).
    pub const ALL: [Pic; 88] = {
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
            TecladoAcentos, TecladoApagar, TecladoEspaco, TecladoPronto, SairJogo,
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
            TecladoAcentos => ("teclado", "acentos"),
            TecladoApagar => ("teclado", "apagar"),
            TecladoEspaco => ("teclado", "espaco"),
            TecladoPronto => ("teclado", "pronto"),
            SairJogo => ("", "ic-sair-jogo"),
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

/// Contract C13: tells once that pad `pad`'s battery is low, as a notice
/// among the achievements' (20/12: [`toast::tell_so`]; over the small window
/// too, after the menu closes if it is open). `pad` is SDL's slot, from 0:
/// the Controle tab says "Controle {slot + 1}", and so does the notice.
pub fn battery_notice(pad: usize, power: BatteryNotice) {
    // (Over the player's benchmark nothing of ours is drawn but its panel.)
    if crate::bench::product() {
        return;
    }
    toast::tell_so(larp_core::i18n::text("battery.notice_title"), battery_words(pad, power), Badge::Battery);
}

/// What that notice says.
fn battery_words(pad: usize, power: BatteryNotice) -> String {
    use larp_core::i18n::format;
    match power {
        BatteryNotice::Low(percent) => format("battery.notice", &[&(pad + 1), &percent]),
        BatteryNotice::Empty => format("battery.notice_empty", &[&(pad + 1)]),
    }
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

/// FAVELA (20/12): the steps of an option that is a scale (low to ultra, a
/// number), from the least to the most, and where its value stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ladder {
    pub steps: usize,
    /// The step of the value, from 0; `None`: not known, or a choice that is
    /// no step of the scale (automatic).
    pub at: Option<usize>,
    /// The value is the game's own, not one the player chose: its step is
    /// drawn in outline, the others empty.
    pub outlined: bool,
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
    /// FAVELA (20/12, the owner's order): where the value stands on its
    /// scale, drawn under it; `None`: no scale (a name, a switch, a reading).
    pub ladder: Option<Ladder>,
    /// FAVELA (20/12): a field to write in, not an option: `Some(true)` with
    /// the player's words in `label`, `Some(false)` with an example there.
    pub field: Option<bool>,
    /// Where the option is kept, small after its label (a search's results).
    pub place: String,
    /// FAVELA (22/12): the line does nothing as things are (or its value is
    /// not the player's to choose): drawn quiet; `status` says why.
    pub dim: bool,
}

/// FAVELA (20/12): a group of tabs: the bar over the menu has one name for
/// each, and the column beside the options only the chosen one's tabs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Group {
    pub name: String,
    /// The places in [`Screen::tabs`] of its tabs.
    pub tabs: Vec<usize>,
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
    /// FAVELA (20/12): the groups of the tabs; empty: one column of them all,
    /// as before. [`Screen::group_keys`]: what goes to the group before and
    /// after, drawn at the bar's ends (none: nothing there).
    pub groups: Vec<Group>,
    pub group_keys: Option<(HintPart, HintPart)>,
    /// The frame rate now, beside the menu's name; empty: none.
    pub live: String,
    /// The keyboard under the search, for a pad ([`teclado`]).
    pub keyboard: Option<teclado::Keyboard>,
    /// 22/12: the player's pad, or keyboard and mouse, drawn over the lines
    /// ([`desenho`]); `None`: none, the menu as before.
    pub drawing: Option<desenho::Drawing>,
    /// 23/12: the column at the right of the list, with the chosen option's
    /// comparison picture over its words ([`fotos`]); `None`: none, the words
    /// under the chosen line as before.
    pub side: Option<fotos::Side>,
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
            groups: Vec::new(),
            group_keys: None,
            live: String::new(),
            keyboard: None,
            drawing: None,
            side: None,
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
    /// FAVELA (20/12): a group of tabs, by its place in [`Screen::groups`].
    Group(usize),
    /// A key of the virtual keyboard, by its place in [`teclado::cells`].
    Key(usize),
    /// A part of the drawing, by its place in [`desenho::Drawing::parts`].
    Part(usize),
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

/// Whether `a` and `b` show the same, but for the pointer's light and press
/// (and the frame rate in the head, and the key the virtual keyboard is on:
/// neither moves a thing the pointer answers).
fn same_content(a: &Shown, b: &Shown) -> bool {
    match (a, b) {
        (Shown::Menu(a), Shown::Menu(b)) => {
            let (hover, pressed) = (a.hover, a.pressed);
            // (A keyboard that came, went or changed page is another thing under the pointer.)
            let keyboard = match (&a.keyboard, &b.keyboard) {
                (Some(x), Some(y)) if x.page == y.page => a.keyboard.clone(),
                _ => b.keyboard.clone(),
            };
            // (A button lit or let go on the drawing moves nothing.)
            let drawing = match (&a.drawing, &b.drawing) {
                (Some(x), Some(y)) if x.same_places(y) => a.drawing.clone(),
                _ => b.drawing.clone(),
            };
            *a == Screen { hover, pressed, live: a.live.clone(), keyboard, drawing, ..b.clone() }
        }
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

/// FAVELA (20/12): how far down the list's scroll bar `y` is (a fraction of
/// the client area, as [`hit`]'s): 0 at its top, 1 at its foot.
pub fn scroll_part(y: f32) -> Option<f32> {
    let laid = LAID.lock().unwrap_or_else(|e| e.into_inner());
    let Some((layout::Laid::Menu(l), size, _)) = laid.as_ref() else { return None };
    let track = l.scroll?.track;
    let at = point_of(0.0, y, *size, l.scale)?;
    Some(((at.y - track.min.y) / track.height().max(1.0)).clamp(0.0, 1.0))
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

/// The notice of an achievement unlocked ([`toast`]): its picture with a cup
/// on it, a line that says so (and the points), the achievement's name and
/// what it was for, at the right side, where it slides in and out
/// ([`slide`]); or a small one of something else (`badge`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Toast {
    says: String,
    title: String,
    /// What it was for; empty for none.
    about: String,
    /// The achievement's own picture, or ours (`own` says which).
    art: notice_art::Art,
    own: bool,
    /// FAVELA's platinum: in its own colour, with sparks, and longer.
    special: bool,
    /// When it came and when it goes: where it is drawn.
    clock: slide::Clock,
    /// What is no achievement: a small pill with this badge and the two
    /// lines, no picture ([`toast::tell_so`]).
    badge: Option<Badge>,
}

/// The drawing in the round badge of a notice that is no achievement's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    /// A flag: a moment marked in the log ([`crate::overlay::marca`]).
    Flag,
    /// A pad's battery.
    Battery,
}

/// What is shown and its number, one more at each change. Held while the
/// overlay is told, which never takes it with a lock of its own.
static SCREEN: Mutex<Option<(u64, Shown)>> = Mutex::new(None);
static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// B37 (F10 input plan, 16/12): the second slot, only for a notice of an
/// achievement with the small window (drawn clear of it; the small window stays
/// in `SCREEN`, never replaced by the notice). Its number is `NUMBER`'s too.
/// Taken in `SCREEN`'s lock, never the other way round.
static OVER: Mutex<Option<(u64, Toast)>> = Mutex::new(None);

/// The notice over the small window, if the small window is what is shown.
/// Called with `SCREEN`'s lock held (`slot`).
pub(crate) fn over(slot: &Option<(u64, Shown)>) -> Option<Toast> {
    if !matches!(slot, Some((_, Shown::Compact(_)))) {
        return None;
    }
    OVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, t)| t.clone())
}

/// The second slot emptied (the menu came, or nothing is shown).
fn clear_over() {
    *OVER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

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
        clear_over();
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
            vec![span(2, &line.label, Tone::Text), span(30, look::bare(&line.value), line.tone)]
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
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    // (B37: the menu is never covered: a notice over the small window goes.)
    clear_over();
    put(&mut slot, Shown::Menu(screen), panel);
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

/// As [`picture`], of the PNG in `bytes` (one that comes with the program).
pub(crate) fn picture_of(bytes: &[u8]) -> Option<((u32, u32), Vec<u8>)> {
    look::png(bytes.to_vec()).map(|p| (p.size, p.rgba))
}

/// Reduced motion (the settings' `menu_reduce_motion`): a notice is there and
/// then is not, without sliding.
pub fn set_calm(on: bool) {
    slide::set_calm(on);
}

/// Whether generation waits for the picture about to be presented: a notice
/// slides in it and `LARP_NOTICE_PAUSE=1` ([`slide::moving`]).
pub(crate) fn notice_moving() -> bool {
    slide::moving()
}

/// Whether what is shown is a notice alone: its plain panel, where the look
/// cannot be drawn, goes to the right side too (`crate::overlay`).
pub(crate) fn notice_alone() -> bool {
    matches!(SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), Some((_, Shown::Toast(_))))
}

/// FAVELA (20/12): whether the menu, or a window of ours that takes the keys,
/// is open (the small window pinned over the game is not one).
pub(crate) fn opened() -> bool {
    matches!(SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref(), Some((_, shown)) if !matches!(shown, Shown::Compact(_)))
}

/// Shows no menu from the next present on.
pub fn hide() {
    let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
    crate::overlay::hide();
    *slot = None;
    clear_over();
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
/// engine at the right side of the screen: each slides in from the edge,
/// stays and slides out ([`slide`]), after the menu is closed and the game is
/// shown, never over the menu (one cut short by the menu comes again when it
/// closes). The achievement's picture is read and made ready before
/// the notice comes in ([`notice_art`]), on this module's threads, never the
/// title's. `LARP_ACHIEVEMENT_NOTICE=0` leaves them out. What is no
/// achievement (a moment marked in the log, a pad's battery) is told among
/// them, smaller and for less time ([`toast::tell_so`]).
pub mod toast {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use super::notice_art::{self, Had};
    use super::slide::Clock;
    use super::{Badge, NUMBER, OVER, Panel, Row, SCREEN, Shown, Span, Toast, Tone, put};

    const STAYS: Duration = Duration::from_secs(5);
    /// The platinum's, once in a player's life, stays longer.
    const STAYS_SPECIAL: Duration = Duration::from_secs(9);
    /// What is not an achievement stays less: it answers the player's press.
    const STAYS_SHORT: Duration = Duration::from_millis(2500);
    /// Whole for at least this long, it was seen: cut short after it, it is
    /// not shown again.
    const SEEN: Duration = Duration::from_millis(3500);
    /// How often it is looked at while it stays.
    const LOOK: Duration = Duration::from_millis(50);
    const BETWEEN: Duration = Duration::from_millis(600);
    /// The most it waits to be drawn the first time (the look's files are
    /// read then) before its time runs all the same.
    const FIRST: Duration = Duration::from_secs(2);
    /// The most waiting: past it the oldest is dropped (the launcher tells
    /// it: it is never marked as told).
    const MOST: usize = 128;

    /// An achievement to tell.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Notice {
        /// The contract's id (`jogo.3`, `favela.menu-do-motor`).
        pub(crate) id: String,
        pub(crate) title: String,
        pub(crate) about: String,
        pub(crate) points: Option<u32>,
        /// The folder of the pictures, and the file's name there without its
        /// ending.
        pub(crate) folder: Option<PathBuf>,
        pub(crate) picture: String,
        /// An example (the test key): nothing was unlocked, nothing is kept.
        pub(crate) example: bool,
    }

    /// What waits to be told.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) enum Waiting {
        Achievement(Notice),
        /// Something else: its small line, the line under it and its badge.
        Other { says: String, title: String, badge: Badge },
    }

    static QUEUE: Mutex<VecDeque<Waiting>> = Mutex::new(VecDeque::new());
    static RUNNING: AtomicBool = AtomicBool::new(false);

    /// Tells `notice`, after those before it.
    pub(crate) fn push(notice: Notice) {
        if std::env::var_os("LARP_ACHIEVEMENT_NOTICE").is_some_and(|v| v == "0") {
            return;
        }
        enqueue(Waiting::Achievement(notice));
    }

    /// Tells `title` under `says` (its small line), with `badge`: what is no
    /// achievement (a moment marked, a pad's battery), so
    /// `LARP_ACHIEVEMENT_NOTICE` does not leave it out.
    pub fn tell_so(says: &str, title: String, badge: Badge) {
        enqueue(Waiting::Other { says: says.to_owned(), title, badge });
    }

    /// `next` put last of those that wait. A moment marked takes the place of
    /// the one before it, if that still waits: only the last is news.
    pub(crate) fn wait_in(queue: &mut VecDeque<Waiting>, next: Waiting) {
        let mark = |w: &Waiting| matches!(w, Waiting::Other { badge: Badge::Flag, .. });
        if mark(&next) {
            queue.retain(|w| !mark(w));
        }
        if queue.len() >= MOST
            && let Some(Waiting::Achievement(old)) = queue.pop_front()
        {
            tracing::warn!(target: "larp_gpu::achievements", id = old.id, "achievements: too many notices waiting, the oldest dropped (the launcher tells it)");
        }
        queue.push_back(next);
    }

    fn enqueue(next: Waiting) {
        wait_in(&mut QUEUE.lock().unwrap_or_else(|e| e.into_inner()), next);
        if !RUNNING.swap(true, Ordering::AcqRel) {
            let spawned = std::thread::Builder::new().name("favela-achievement-notice".into()).spawn(run);
            if spawned.is_err() {
                RUNNING.store(false, Ordering::Release);
            }
        }
    }

    impl Toast {
        /// What is shown of `n`, with its picture (`own`: the achievement's).
        pub(crate) fn of(n: &Notice, art: notice_art::Art, own: bool) -> Toast {
            use larp_core::i18n::text;
            let special = n.id == crate::achievements::PLATINUM;
            let mut says = text(match () {
                () if special => "achievement.platinum",
                () if crate::achievements::from_save(&n.id) => "achievement.from_save",
                () => "achievement.unlocked",
            })
            .to_owned();
            if let Some(points) = n.points {
                says = format!("{says}  \u{b7}  {points} {}", text("achievement.points"));
            }
            if n.example {
                says = format!("{}  \u{b7}  {says}", text("achievement.example"));
            }
            Toast { says, title: n.title.clone(), about: n.about.clone(), art, own, special, clock: Clock::new(), badge: None }
        }

        /// What is shown of something that is no achievement.
        pub(crate) fn other(says: String, title: String, badge: Badge) -> Toast {
            Toast { says, title, about: String::new(), art: notice_art::Art::none(), own: false, special: false, clock: Clock::new(), badge: Some(badge) }
        }
    }

    /// `toast` in place of `before` (its number; `None`: of nothing). None if
    /// something else is shown.
    pub(crate) fn step(before: Option<u64>, toast: &Toast) -> Option<u64> {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().map(|s| s.0) != before {
            return None;
        }
        let line = format!("{}: {}", toast.says, toast.title);
        let columns = larp_core::i18n::display_width(&line) as u16 + 2;
        let row = Row { band: super::Band::Plain, spans: vec![Span { column: 1, text: line, tone: Tone::Text }] };
        Some(put(&mut slot, Shown::Toast(toast.clone()), Panel { columns, rows: vec![row] }))
    }

    fn end(number: u64) {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| s.0 == number) {
            crate::overlay::hide();
            *slot = None;
        }
    }

    /// B37: `toast` with the small window, in place of `before`
    /// (its number in the second slot; `None`: of nothing). None unless the
    /// small window is shown and the slot is as left. The small window's
    /// number moves on too: it is drawn again, with the notice (its layout
    /// stays fresh: its content is the same).
    pub(crate) fn step_over(before: Option<u64>, toast: &Toast) -> Option<u64> {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        let Some((number, Shown::Compact(_))) = slot.as_mut() else { return None };
        let mut over = OVER.lock().unwrap_or_else(|e| e.into_inner());
        if over.as_ref().map(|o| o.0) != before {
            return None;
        }
        let n = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
        *number = n;
        *over = Some((n, toast.clone()));
        Some(n)
    }

    /// B37: the notice taken off the small window, if it is still the one there.
    pub(crate) fn end_over(n: u64) {
        let mut slot = SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        let mut over = OVER.lock().unwrap_or_else(|e| e.into_inner());
        if over.as_ref().is_some_and(|o| o.0 == n) {
            *over = None;
            if let Some((number, Shown::Compact(_))) = slot.as_mut() {
                *number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
            }
        }
    }

    /// Whether notice `n` is still what is shown (alone, or over the small
    /// window).
    fn still(n: u64, over_small: bool) -> bool {
        if over_small {
            OVER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|o| o.0 == n)
        } else {
            SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.0 == n)
        }
    }

    /// Where a notice may come in: alone, with the game shown and nothing
    /// else on it (`Some(false)`), or over the small window (`Some(true)`,
    /// B37: no longer held back while it is open). Never over the menu.
    fn free() -> Option<bool> {
        if crate::splash::seen() || crate::splash::up() {
            return None;
        }
        match SCREEN.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            None => Some(false),
            Some((_, Shown::Compact(_))) => Some(true),
            Some(_) => None,
        }
    }

    /// Shows `toast`, alone or with the small window, for `stays`; false if
    /// something else came in its way before it was in its place for `seen`
    /// (it is to come again). It is put there once: each picture presented
    /// moves it by its clock, which starts at the first that draws it.
    pub(super) fn tell(toast: &Toast, over_small: bool, stays: Duration, seen: Duration) -> bool {
        let toast = Toast { clock: Clock::new(), ..toast.clone() };
        let number = if over_small { step_over(None, &toast) } else { step(None, &toast) };
        let Some(number) = number else { return false };
        let asked = Instant::now();
        while toast.clock.drawn().is_none() && asked.elapsed() < FIRST {
            if !still(number, over_small) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let (comes, goes) = toast.clock.takes();
        let whole = toast.clock.came(Instant::now()) + comes;
        let until = whole + stays;
        loop {
            let now = Instant::now();
            if now >= until {
                break;
            }
            if !still(number, over_small) {
                return now.checked_duration_since(whole).is_some_and(|d| d >= seen);
            }
            std::thread::sleep(LOOK.min(until - now));
        }
        toast.clock.goes(Instant::now());
        // (A little more, so that the last picture drawn is without it.)
        std::thread::sleep(goes + LOOK);
        if over_small { end_over(number) } else { end(number) }
        true
    }

    /// Waits until a notice may come in ([`free`]); says where.
    fn wait_free() -> bool {
        loop {
            match free() {
                Some(over_small) => return over_small,
                None => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    }

    fn run() {
        loop {
            let next = QUEUE.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
            let Some(next) = next else {
                RUNNING.store(false, Ordering::Release);
                // One pushed in between starts no runner of its own: take it.
                if QUEUE.lock().unwrap_or_else(|e| e.into_inner()).is_empty() || RUNNING.swap(true, Ordering::AcqRel) {
                    return;
                }
                continue;
            };
            let notice = match next {
                Waiting::Achievement(notice) => notice,
                Waiting::Other { says, title, badge } => {
                    let toast = Toast::other(says, title, badge);
                    // (Whole for a moment, it was seen; cut short before, again.)
                    while !tell(&toast, wait_free(), STAYS_SHORT, Duration::ZERO) {
                        std::thread::sleep(BETWEEN);
                    }
                    std::thread::sleep(BETWEEN);
                    continue;
                }
            };
            // The picture first: the notice never comes in without one.
            let from = std::time::Instant::now();
            let mut reading = notice_art::Reading::default();
            let mut ready = || reading.ready(notice.folder.clone(), &notice.picture, notice_art::MOST_WAIT);
            let (art, mut had) = ready();
            let ms = from.elapsed().as_millis() as u64;
            let mut toast = Toast::of(&notice, art, had == Had::Own);
            let mut times = 0u32;
            loop {
                let over_small = wait_free();
                times += 1;
                // Late, or busy a moment ago (a burst of unlocks while the
                // title loads, the launcher fetching it): once more.
                if matches!(had, Had::Late | Had::Unreadable) || (had == Had::Missing && times > 1) {
                    let (art, now) = ready();
                    toast = Toast::of(&notice, art, now == Had::Own);
                    had = now;
                }
                // (Cut short by the menu: again, before the others.)
                let whole = tell(&toast, over_small, if toast.special { STAYS_SPECIAL } else { STAYS }, SEEN);
                std::thread::sleep(BETWEEN);
                if whole {
                    break;
                }
            }
            let picture = match had {
                Had::Own => "its own",
                Had::Missing => "ours (no file)",
                Had::Unreadable => "ours (its file does not read)",
                Had::Late => "ours (its file took too long)",
            };
            tracing::info!(target: "larp_gpu::achievements", id = notice.id, picture, ms, times, example = notice.example, "achievements: the notice was shown");
            if !notice.example {
                crate::achievements::told(&notice.id);
            }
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
    // (Those reached: a tab in no group is not.)
    let n = if screen.groups.is_empty() { screen.tabs.len() } else { screen.groups.iter().map(|g| g.tabs.len()).sum() };
    let head = format!("< {tab} >  {}/{n}", screen.tab + 1);
    let mut rows = vec![row(Band::Title, vec![span(1, &screen.title, Tone::Heading), span(40, &head, Tone::Value)])];
    let top = (screen.at + 1).saturating_sub(PLAIN_LINES);
    for slot in 0..PLAIN_LINES {
        let spans = screen.lines.get(top + slot).map_or_else(Vec::new, |line| {
            if line.header {
                return vec![span(1, &line.label, Tone::Heading)];
            }
            // B36: one pair of arrows, whatever the sender wrote around the value.
            let value = if line.choosing { format!("< {} >", look::bare(&line.value)) } else { line.value.clone() };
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

    /// A notice of `title` with our own picture.
    pub(super) fn toast_of(title: &str) -> Toast {
        Toast {
            says: "Conquista desbloqueada".into(),
            title: title.into(),
            about: "Jogou pela primeira vez no motor FAVELA.".into(),
            art: notice_art::scene(),
            own: false,
            special: false,
            clock: slide::Clock::of(false),
            badge: None,
        }
    }

    /// A notice the menu cuts short is told to come again; one seen for long
    /// enough, or whole, is not. (Before 20/12 the menu opened half a second
    /// after it was in and the notice counted as shown.)
    #[test]
    fn aviso_cortado_pelo_menu_volta() {
        use std::time::Duration;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        let toast = toast_of("Cortada");
        let cut = |seen: Duration| {
            std::thread::scope(|s| {
                let told = s.spawn(|| toast::tell(&toast, false, Duration::from_secs(60), seen));
                // The menu opens once the notice is whole.
                // (Nothing draws here: this stands for the first picture.)
                loop {
                    if let Some((_, Shown::Toast(t))) = SCREEN.lock().unwrap().as_ref() {
                        t.clock.came(std::time::Instant::now());
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                std::thread::sleep(slide::COMES + Duration::from_millis(150));
                show(screen(3, 1));
                told.join().unwrap()
            })
        };
        assert!(!cut(Duration::from_secs(50)), "cut short: it comes again");
        hide();
        assert!(cut(Duration::ZERO), "seen for long enough: it does not");
        hide();
        assert!(toast::tell(&toast, false, Duration::from_millis(10), Duration::from_secs(50)), "whole");
        assert!(SCREEN.lock().unwrap().is_none(), "and gone");
    }

    /// A notice cut short while it still slides in comes again, even one that
    /// counts as seen at once; and put once, it is not put again as it moves.
    #[test]
    fn aviso_cortado_na_entrada_volta() {
        use std::sync::atomic::Ordering::Relaxed;
        use std::time::Duration;
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        let toast = toast_of("Na entrada");
        let told = std::thread::scope(|s| {
            let told = s.spawn(|| toast::tell(&toast, false, Duration::from_secs(60), Duration::ZERO));
            let number = loop {
                if let Some((n, Shown::Toast(t))) = SCREEN.lock().unwrap().as_ref() {
                    t.clock.came(std::time::Instant::now());
                    break *n;
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            std::thread::sleep(slide::COMES / 4);
            assert_eq!(NUMBER.load(Relaxed), number, "laid out once");
            show(screen(3, 1));
            told.join().unwrap()
        });
        assert!(!told, "it comes again");
        hide();
    }

    /// B37 `aviso_e_janelinha_juntos`: a notice comes over the small window
    /// (in the second slot, the small window kept and drawn again with it),
    /// goes when the menu opens, and never covers the menu.
    #[test]
    fn aviso_e_janelinha_juntos_nos_dois_lugares() {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        hide();
        let one = toast_of("Primeira partida");
        assert!(toast::step_over(None, &one).is_none(), "nothing shown: not over anything");
        show_compact(compact(true));
        let before = SCREEN.lock().unwrap().as_ref().map(|s| s.0).unwrap();
        let first = toast::step_over(None, &one).expect("over the small window");
        {
            let slot = SCREEN.lock().unwrap();
            assert!(matches!(slot.as_ref(), Some((n, Shown::Compact(_))) if *n == first && first > before), "drawn again");
            assert_eq!(over(&slot).map(|t| t.title), Some("Primeira partida".to_owned()));
        }
        assert!(fresh(first), "the small window's layout still answers the pointer");
        assert!(toast::step_over(None, &toast_of("Outra")).is_none(), "one notice at a time");
        let second = toast::step_over(Some(first), &one).unwrap();
        // The small window changes under it (a line chosen): the notice stays.
        let mut small = compact(true);
        small.at = 4;
        show_compact(small);
        assert!(over(&SCREEN.lock().unwrap()).is_some());
        let third = toast::step_over(Some(second), &one).unwrap();
        toast::end_over(third);
        assert!(over(&SCREEN.lock().unwrap()).is_none());
        assert!(matches!(SCREEN.lock().unwrap().as_ref(), Some((_, Shown::Compact(_)))), "the small window stays");
        // The menu opens: the notice goes, and does not come back over it.
        let fourth = toast::step_over(None, &one).unwrap();
        show(screen(3, 1));
        assert!(over(&SCREEN.lock().unwrap()).is_none());
        assert!(toast::step_over(Some(fourth), &one).is_none());
        assert!(toast::step_over(None, &one).is_none());
        hide();
    }

    /// B36 `sem_setas_duplas` in the plain panel: one pair of arrows.
    #[test]
    fn sem_setas_duplas_no_painel_simples() {
        let mut s = screen(3, 1);
        s.lines[1].value = "\u{2039}  banshee  \u{203a}".into();
        let panel = plain(&s);
        let texts: Vec<&str> = panel.rows.iter().flat_map(|r| r.spans.iter().map(|s| s.text.as_str())).collect();
        assert!(texts.contains(&"< banshee >"), "{texts:?}");
        assert!(!texts.iter().any(|t| t.contains('\u{2039}')));
        let mut c = compact(true);
        c.lines[3].value = "\u{2039} banshee \u{203a}".into();
        let panel = plain_compact(&c);
        assert!(panel.rows.iter().flat_map(|r| &r.spans).any(|s| s.text == "banshee"));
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
            assert!(["", "selos", "botoes", "teclado"].contains(&folder), "{pic:?}");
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
    }

    /// (The words alone: telling them starts the notices' thread, which
    /// would show them in the one screen the other tests look at.)
    #[test]
    fn a_pads_battery_is_told_by_its_number() {
        let low = battery_words(0, BatteryNotice::Low(25));
        assert!(low.contains('1') && low.contains("25"), "{low}");
        assert!(battery_words(1, BatteryNotice::Empty).contains('2'));
    }

    /// The virtual keyboard's focus and the head's frame rate move nothing
    /// under the pointer; the keyboard coming, going or turning its page does.
    #[test]
    fn the_layout_stays_fresh_only_while_nothing_moves() {
        let with = |keyboard: Option<teclado::Keyboard>, live: &str| Shown::Menu(Screen { keyboard, live: live.into(), ..Screen::default() });
        let on = |page: teclado::KeyPage, at: usize| Some(teclado::Keyboard { page, at, can_erase: true });
        use teclado::KeyPage::{Abc, Accents};
        assert!(same_content(&with(on(Abc, 1), "30 fps"), &with(on(Abc, 9), "31 fps")));
        assert!(!same_content(&with(None, ""), &with(on(Abc, 0), "")), "it came");
        assert!(!same_content(&with(on(Abc, 0), ""), &with(None, "")), "it went");
        assert!(!same_content(&with(on(Abc, 0), ""), &with(on(Accents, 0), "")), "its page");
    }

    /// Moments marked one after another: the last one's notice is told, not
    /// a row of old ones for half a minute; no achievement is left out.
    #[test]
    fn a_new_mark_takes_the_place_of_the_one_waiting() {
        use toast::Waiting::{Achievement, Other};
        let other = |title: &str, badge: Badge| Other { says: "x".into(), title: title.into(), badge };
        let won = |title: &str| {
            Achievement(toast::Notice {
                id: title.into(),
                title: title.into(),
                about: String::new(),
                points: None,
                folder: None,
                picture: String::new(),
                example: false,
            })
        };
        let mut queue = std::collections::VecDeque::new();
        for n in [other("1", Badge::Flag), won("a"), won("b"), other("2", Badge::Flag), other("p", Badge::Battery), other("3", Badge::Flag)] {
            toast::wait_in(&mut queue, n);
        }
        let titles: Vec<&str> = queue.iter().map(|w| match w { Achievement(n) => n.title.as_str(), Other { title, .. } => title }).collect();
        assert_eq!(titles, ["a", "b", "p", "3"]);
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
