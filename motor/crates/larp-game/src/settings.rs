//! The title's graphics settings the layer offers the player (the
//! settings file and the menu over the game, `larp_hle::settings`):
//! where each lies in the title's settings block, its type, the values
//! offered, and when a change reaches the picture.
//!
//! The block (0x6F8 bytes) is the one `frame_settings_mgr_apply` takes
//! and makes current: a profile part at +0x10 and the system part at
//! +0x450, whose graphics part is at +0x460, its advanced graphics part
//! at +0x4E0 and its video part at +0x628. Offsets here are of the
//! block, as read in the title's code.

/// The size of a settings block.
pub const BLOCK_SIZE: usize = 0x6F8;

/// How a field is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// One byte, 0 or 1.
    Bool,
    U32,
    I32,
    F32,
}

/// What an option sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A field of the title's settings block, at this offset.
    Field { at: usize, kind: Kind },
    /// The render size while an upscaler of ours answers the title's, as
    /// a part of the output size (`apps/larp` `fsr_render_size`); with the
    /// title's own, native (1.0) renders at the output's size with its own
    /// temporal anti-aliasing, any other leaves its 2/3 (`apps/larp`
    /// `own_scale`). Native is Series X only (`larp_gpu::dlss`).
    UpscalerScale,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// FAVELA (20/12): the longest the driver's sleep holds a game tick back
    /// (`larp_gpu::reflex::set_sleep_limit`): 0 as long as it says, -1 chosen
    /// by what the card does, else milliseconds.
    ReflexSleepLimit,
    /// FAVELA: NVIDIA Reflex 2 Frame Warp (`larp_gpu::framewarp`), experimental:
    /// 0 off, 1 on. Never with frame generation; needs Reflex and NVIDIA's
    /// component.
    FrameWarp,
    /// FAVELA (14/12): Intel Xe Low Latency's low latency mode while Intel's
    /// swap chain presents (`larp_gpu::xefg`): 0 off, 1 on (the default).
    /// While XeSS Frame Generation generates it stays on whatever is asked:
    /// Intel's library generates only with it.
    Xell,
    /// AMD's low latency mode, Anti-Lag 2 (`larp_gpu::antilag`): 0 off, 1
    /// on. With Reflex also on, one of the two runs, by the card
    /// (`larp_gpu::antilag::choose`).
    AntiLag,
    /// The frame rate AMD's driver holds the game under while Anti-Lag 2
    /// is on (`larp_gpu::antilag::set_max_fps`): 0 no limit.
    AntiLagMaxFps,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR; FAVELA (14/12): 3 Intel XeSS
    /// (`larp_gpu::xess`).
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
    /// FAVELA: DLSS Ray Reconstruction in DLSS Super Resolution's place
    /// (`larp_gpu::rr`): 0 off, 1 on.
    RayReconstruction,
    /// Live exposure brightness offset in EV (`larp_gpu::planes`): -2.0 to +2.0.
    Exposure,
    /// FAVELA's ambient light (`larp_gpu::ambient`): its strength, 0 off.
    Ambient,
    /// FAVELA: how the game's window sits on the screen (`larp_gpu::display_mode`): 0 full
    /// screen, 1 a borderless window over its monitor, 2 a window with its frame. Until the
    /// three modes it was the borderless switch (`borderless = on|off`), still read
    /// ([`LEGACY_BORDERLESS_KEY`]).
    DisplayMode,
    /// The pictures frame generation makes to each of the title's frames
    /// (`larp_gpu::dlssfg`): 0 none, 1 to 5 (2x to 6x); 100 dynamic (FAVELA:
    /// as many as bring the pictures shown to [`Target::FrameGenerationTarget`],
    /// `larp_gpu::dlssfg::DYNAMIC`), 101 NVIDIA's dynamic
    /// (`larp_gpu::dlssfg::DYNAMIC_NVIDIA`). Until 5x and 6x, 4 and 5 were
    /// the two dynamic ones: the settings file's number 4 or 5 is still read
    /// as them (`larp_hle::settings`); its words are as they were.
    FrameGeneration,
    /// FAVELA: the frame rate dynamic frame generation aims at
    /// (`larp_gpu::dlssfg::ask_target`): 0 the monitor's refresh, else 30 to
    /// 1000 frames a second.
    FrameGenerationTarget,
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR; FAVELA
    /// (14/12): 3 Intel XeSS Frame Generation (`larp_gpu::xefg`), which goes
    /// with `frame_generation_backend = xess` ([`xess_follow`]) and takes hold
    /// at the next start (Intel's swap chain is made once).
    FrameGenerator,
    /// FAVELA: how DLSS frame generation reaches the driver
    /// (`larp_gpu::slfg::ask_backend`): 0 the layer's own NGX path, 1 NVIDIA
    /// Streamline (which alone gives NVIDIA's own dynamic, 101 of
    /// [`Target::FrameGeneration`]); FAVELA (14/12): 2 Intel XeSS Frame
    /// Generation with XeLL, Intel's swap chain (`larp_gpu::xefg`). Taken once,
    /// before the device (Streamline) or the swap chain (XeSS-FG) is made.
    FrameGenerationBackend,
    /// FAVELA: DLSS 5, NVIDIA's neural rendering (`larp_gpu::nr`): 0 off, 1 on
    /// (held off there until its picture is proven).
    NeuralRendering,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// FAVELA: the title's own first-person view (`larp_hle::firstperson`,
    /// from larpcity/larp PR #2767): 0 off, 1 on. Off by default; while off
    /// nothing of it acts.
    FirstPerson,
    /// FAVELA: the crowd's density (`larp_hle::population`, from
    /// larpcity/larp PR #2563): a multiplier of the title's own people's
    /// density getters, 0 to 1.5; 1 (100%, the default) is the title's own,
    /// and then nothing is placed in its code.
    CrowdDensity,
    /// FAVELA: the traffic's density (`larp_hle::population`): a multiplier
    /// of the title's road and parked vehicles' density getters, as
    /// [`Target::CrowdDensity`].
    TrafficDensity,
    /// FAVELA: one scale of the distances of detail (from larpcity/larp PR
    /// #6574): the title's own object detail distance (`lod_scale`) and grass
    /// detail distance (`grass_lod`) times it, and below 1 its small object
    /// cull size (`small_cull_threshold`) larger by as much
    /// (`larp_hle::settings` `scaled_draw_value`). A raw value of one of the
    /// three in the file wins over it for that one. 1 (100%, the default) is
    /// the title's own, and then nothing of it is written.
    DrawScale,
    /// FAVELA: a gameplay mechanic of the F10 tab Mecânicas
    /// (`larp_hle::mechanics`): what it sets and how, by [`Mechanic`].
    /// Off (the game's own) by default; while so nothing of it acts.
    Mechanic(Mechanic),
    /// Display language for the layer's menu, overlay and advisor
    /// (`larp_core::i18n`): index into `LANGUAGE_TAGS`, or `None` for auto.
    Language,
    /// The performance panel in the corner (`larp_gpu::overlay::perf`): 0
    /// none, 1 simple, 2 detailed, 3 full. F9 goes round them and writes the
    /// choice here; none from the factory (the owner's order of 20/12).
    FpsCounter,
    /// FAVELA (13/12): how much of the processor the preparation of the
    /// shaders may take (`larp_gpu::prep::set_cpu_limit`), in percent: 50, 80,
    /// 90 or 100 (every pipeline worker, as before).
    PrepCpuLimit,
    /// The console the title sees (`larp_gpu::console`): 0 Series X, 1
    /// Series S. `larp run` reads it before the title starts.
    Console,
    /// FAVELA (13/12): HDR10 presentation (`larp_gpu::hdr`), one of its three
    /// values by [`HdrPart`]. Taken once, when the swap chain is made: a
    /// change waits for the next start; `LARP_HDR*`, read by `larp_gpu::hdr`
    /// itself, win over the file there (the rows name no variable, as the
    /// display mode's: the launcher sends the file's values, and F10 still
    /// changes them).
    Hdr(HdrPart),
    /// How the title's rays are traced (`larp_gpu::ask_host_ray_tracing`): 0 off, 1 on the
    /// host's ray-tracing cores (written `on`, as the switch before), 2 emulated. `larp run`
    /// reads it before the title starts.
    HostRt,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
    /// FAVELA (22/12): the shape of the screen, a way to choose the size above by it: read from
    /// the resolution and never kept (`larp_hle::settings` menu `formato`).
    ScreenShape,
    /// FAVELA (19/12): a screen effect of the title's camera kept (1, the
    /// title's own) or left out (0), by [`CameraEffect`].
    Camera(CameraEffect),
    /// FAVELA (19/12): how the frame counter and F9's panel are drawn
    /// (`larp_gpu::overlay`), by [`OverlayPart`].
    Overlay(OverlayPart),
    /// FAVELA (19/12): the layer's caches given up when the card's use passes
    /// the system's budget (`larp_gpu::cardmem::ask_trim`): 0 off, 1 on.
    VramTrim,
    /// FAVELA (22/12): rain in the season's wet weathers that bring none in
    /// the free roam (`larp_hle::rainfix`): 0 off, 1 on.
    RainFix,
    /// FAVELA (16/12, build de teste do dono): an experiment in measurement: the variable `.0`
    /// (a `LARP_*` switch) given the value `.1` at the next start when the line is on
    /// (`larp_hle::settings::apply_experiments`, before the title and any translation read it),
    /// unless the variable is already set. Off by default.
    Experiment(&'static str, &'static str),
}

impl Target {
    /// The text of what the layer does with one of its own options left
    /// at default; `None` for a field of the title's, whose default is the
    /// title's value.
    pub const fn layer_default(self) -> Option<&'static str> {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => None,
            Target::Upscaler => Some("DLSS where the card has it, else FSR"),
            Target::UpscalerScale => Some("performance"),
            Target::Sharpening | Target::RayReconstruction => Some("off"),
            Target::Exposure => Some("0.0 EV"),
            Target::Ambient => Some("1.3"),
            Target::DisplayMode => Some("the launcher's, else fullscreen"),
            Target::Reflex => Some("on"),
            Target::ReflexSleepLimit => Some("off"),
            Target::FrameWarp => Some("off"),
            Target::Xell => Some("on"),
            Target::AntiLag => Some("off"),
            Target::AntiLagMaxFps => Some("off"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerationTarget => Some("monitor"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::FrameGenerationBackend => Some("ngx"),
            Target::NeuralRendering => Some("off"),
            Target::TextureDetail => Some("full"),
            Target::FirstPerson => Some("off"),
            Target::CrowdDensity | Target::TrafficDensity => Some(DENSITY_DEFAULT),
            Target::DrawScale => Some(DRAW_SCALE_DEFAULT),
            Target::Mechanic(Mechanic::Fov(_)) => Some("game"),
            Target::Mechanic(Mechanic::VehicleAutoCenter) => Some("on"),
            Target::Mechanic(Mechanic::NoLetterbox) => Some("off"),
            Target::Mechanic(Mechanic::HudPlacement) => Some("edges"),
            Target::Language => Some("English"),
            Target::FpsCounter => Some("off"),
            Target::PrepCpuLimit => Some("100%"),
            Target::Console => Some("series-x"),
            Target::HostRt => Some("off"),
            Target::Hdr(HdrPart::Output) => Some("off"),
            Target::Hdr(HdrPart::MaxNits) => Some("auto"),
            Target::Hdr(HdrPart::PaperWhite) => Some("150"),
            Target::Experiment(..) => Some("off"),
            Target::Camera(_) => Some("on"),
            Target::Overlay(OverlayPart::Position) => Some("top_left"),
            Target::Overlay(OverlayPart::Opacity | OverlayPart::Size) => Some("100%"),
            Target::Overlay(OverlayPart::Graph) => Some("12s"),
            Target::VramTrim | Target::RainFix => Some("off"),
            Target::ScreenShape => Some("auto"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            // (the composite scale writes three fields of the block)
            Target::Field { .. } | Target::OutputSize { .. } | Target::DrawScale => true,
            Target::UpscalerScale
            | Target::Reflex
            | Target::ReflexSleepLimit
            | Target::FrameWarp
            | Target::Xell
            | Target::AntiLag
            | Target::AntiLagMaxFps
            | Target::Upscaler
            | Target::Sharpening
            | Target::RayReconstruction
            | Target::Exposure
            | Target::Ambient
            | Target::DisplayMode
            | Target::FrameGeneration
            | Target::FrameGenerationTarget
            | Target::FrameGenerator
            | Target::FrameGenerationBackend
            | Target::NeuralRendering
            | Target::TextureDetail
            | Target::FirstPerson
            | Target::CrowdDensity
            | Target::TrafficDensity
            | Target::Mechanic(_)
            | Target::FpsCounter
            | Target::PrepCpuLimit
            | Target::Console
            | Target::HostRt
            | Target::Hdr(_)
            | Target::Experiment(..)
            | Target::Camera(_)
            | Target::Overlay(_)
            | Target::VramTrim
            | Target::RainFix
            | Target::ScreenShape
            | Target::Language => false,
        }
    }
}

/// FAVELA (19/12): the screen effects of the title's camera the player may
/// leave out ([`Target::Camera`]): the aiming and speed vignette is the
/// title's own code's (`larp_hle::mechanics::aimvignette`), the others its
/// programs' (`larp_gpu::camera`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraEffect {
    Vignette,
    AimVignette,
    DarkEdges,
    HeatHaze,
    DepthOfField,
}

/// FAVELA (19/12): what of the frame counter's and F9's panel an option
/// sets ([`Target::Overlay`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayPart {
    /// The corner: 0 top left, 1 top right, 2 bottom left, 3 bottom right.
    Position,
    /// How opaque the panel's ground is, percent.
    Opacity,
    /// Its size, percent.
    Size,
    /// The graph: 0 none, 1 the last twelve seconds, 2 the last 120 frames.
    Graph,
}

/// FAVELA (13/12): the three values of HDR10 presentation ([`Target::Hdr`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdrPart {
    /// On or off (`hdr`, `LARP_HDR`): HDR10 where Windows has HDR on, else SDR.
    Output,
    /// The peak luminance told to the game, in nits (`hdr_max_nits`,
    /// `LARP_HDR_MAX_NITS`): 0 auto, the display's own (its EDID).
    MaxNits,
    /// The brightness of the interface (SDR white), in nits
    /// (`hdr_paper_white`, `LARP_HDR_PAPER_WHITE`): 80 to 500, 150 by default.
    PaperWhite,
}

/// FAVELA: the gameplay mechanics of the F10 tab Mecânicas (`larp_hle::mechanics`), each one of
/// the layer's own options ([`Target::Mechanic`]). A new one is a variant here, its row in
/// [`SETTINGS`] and its place in `larp_hle::mechanics`; [`is_mechanic`] puts its row in the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mechanic {
    /// The gameplay camera's field of view in one view (`larp_hle::mechanics::fov`, ported from
    /// larpcity/larp): the horizontal degrees at 16:9 the game's normal view in it becomes; the
    /// game's own by default.
    Fov(FovView),
    /// The vehicle camera's auto-center (`larp_hle::mechanics::autocenter`, ported from
    /// larpcity/larp #134 and #153): 0 on (the game's), 1 auto (held for a moment after the camera
    /// was turned), 2 off (held where the player left it while in a vehicle).
    VehicleAutoCenter,
    /// The cinema bars of cutscenes and the idle camera (`larp_hle::mechanics::letterbox`, from
    /// skuza-oss/vodka #340): 0 kept (the game's), 1 removed. A code patch made once, at start.
    NoLetterbox,
    /// FAVELA (22/12): where the HUD goes on a screen wider than 16:9
    /// (`larp_hle::mechanics::hud_centro`): 0 at the edges (the game's), 1 inside the 16:9 in the
    /// middle. A hook made once, at start; shown beside the resolution, not in Mecânicas.
    HudPlacement,
}

/// FAVELA: the gameplay views that each have a field of view of their own (larpcity/larp
/// `larp_game::settings::FovView`, PsyX84 #3929).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FovView {
    ThirdOnFoot,
    ThirdVehicle,
    FirstOnFoot,
    FirstVehicle,
}

/// FAVELA: whether the option of `key` is one of the F10 tab Mecânicas: the first-person view
/// and every [`Target::Mechanic`].
pub fn is_mechanic(key: &str) -> bool {
    SETTINGS
        .iter()
        .find(|s| s.key == key)
        .is_some_and(|s| s.key != HUD_PLACEMENT_KEY && matches!(s.target, Target::FirstPerson | Target::Mechanic(_)))
}

/// FAVELA (22/12): the shape of a screen, by the name the menus and the launcher give it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Wide16x9,
    Wide16x10,
    Ultra21x9,
    Ultra32x9,
    Three2,
    Four3,
}

impl Shape {
    pub const ALL: [Shape; 6] = [Shape::Wide16x9, Shape::Wide16x10, Shape::Ultra21x9, Shape::Ultra32x9, Shape::Three2, Shape::Four3];

    pub const fn name(self) -> &'static str {
        match self {
            Shape::Wide16x9 => "16:9",
            Shape::Wide16x10 => "16:10",
            Shape::Ultra21x9 => "21:9",
            Shape::Ultra32x9 => "32:9",
            Shape::Three2 => "3:2",
            Shape::Four3 => "4:3",
        }
    }

    /// The shape of a `width` x `height` screen: the nearest, and none more than 3% off (21:9
    /// is sold as 64:27, 43:18 and 12:5, all of them it).
    pub fn of(width: u32, height: u32) -> Option<Shape> {
        if width == 0 || height == 0 {
            return None;
        }
        let aspect = f64::from(width) / f64::from(height);
        let off = |s: Shape| {
            let of = |a: f64| (aspect / a).max(a / aspect);
            match s {
                Shape::Wide16x9 => of(16.0 / 9.0),
                Shape::Wide16x10 => of(1.6),
                Shape::Ultra21x9 => of(64.0 / 27.0).min(of(43.0 / 18.0)).min(of(2.4)),
                Shape::Ultra32x9 => of(32.0 / 9.0),
                Shape::Three2 => of(1.5),
                Shape::Four3 => of(4.0 / 3.0),
            }
        };
        let near = Self::ALL.into_iter().min_by(|a, b| off(*a).total_cmp(&off(*b)))?;
        (off(near) <= 1.03).then_some(near)
    }
}

/// A size as one number, a [`Choice`]'s value for [`Target::OutputSize`]:
/// width x 65536 + height. Both sides are below 65536, so the number is
/// below 2^32 and an f64 holds it exactly; [`size_of`] gives the two back.
pub const fn size(width: u32, height: u32) -> f64 {
    (width as u64 * 65536 + height as u64) as f64
}

/// The width and the height of a number made by [`size`].
pub fn size_of(v: f64) -> (u32, u32) {
    let n = v as u64;
    ((n >> 16) as u32, (n & 0xFFFF) as u32)
}

/// When a changed value reaches the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    /// While it runs: the title does not list the field among those
    /// whose change needs a restart (`frame_settings_needs_restart_cmp`),
    /// and the change goes the way the title's own changes go (its
    /// settings manager's set, then its commit at the manager's update).
    Now,
    /// While it runs, by the title's frame reset: the title lists the
    /// field among those whose change it keeps apart
    /// (`frame_settings_needs_restart_cmp`). Its settings manager's set
    /// puts such a change into its restart-pending block and asks for a
    /// frame reset; at the next frame boundary the render thread commits
    /// the block, gives the alias pool back, runs the 48 callbacks that
    /// make the targets, pools and passes again from the current
    /// settings, and builds the pool anew (the frame reset).
    /// The change goes to the same set as one that takes
    /// effect at once.
    Reset,
    /// At the next start, for the reason given: the field's only reader
    /// runs once.
    Start(&'static str),
}

/// The page of the menu and the section of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// Fields whose effect was read in the title's code, and the layer's
    /// own option.
    Picture,
    /// Fields the title reads whose effect on this host is not known.
    Untested,
    /// FAVELA (16/12): the experiments in measurement ([`Target::Experiment`]), section
    /// `[experimentos]`.
    Experiments,
}

/// One value offered: its text in the file and the menu, and the number
/// stored (as the field's kind; for one of the layer's own options, as its
/// [`Target`] says).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

/// One option of the file and the menu.
#[derive(Debug, Clone, Copy)]
pub struct Setting {
    /// The file's key (ours, not the title's).
    pub key: &'static str,
    pub page: Page,
    pub label: &'static str,
    /// What it does, in one line.
    pub about: &'static str,
    pub target: Target,
    pub choices: &'static [Choice],
    pub when: When,
    /// An environment variable that sets the same thing and wins over
    /// the file.
    pub env: Option<&'static str>,
}

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}

/// FAVELA (14/12): the frame-rate cap's word for its top choice
/// (`frame_rate = unlimited`): the most the title offers, [`FRAME_RATE_MOST`].
pub const FRAME_RATE_UNLIMITED: &str = "unlimited";
/// FAVELA (14/12): the most frames a second the title's frame-rate cap
/// offers (its record's imax, the menu's top; not measured in play above
/// 60 yet): what `unlimited` writes.
pub const FRAME_RATE_MOST: u32 = 144;

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];
/// FAVELA: the crowd's and the traffic's density, as a part of the title's
/// own (larpcity/larp PR #2563's steps).
pub const DENSITY: &[Choice] = &[
    c("0%", 0.0),
    c("10%", 0.10),
    c("25%", 0.25),
    c("40%", 0.40),
    c("50%", 0.50),
    c("65%", 0.65),
    c("75%", 0.75),
    c("85%", 0.85),
    c("100%", 1.0),
    c("125%", 1.25),
    c("150%", 1.50),
];
/// The title's own density: [`DENSITY`]'s 100%.
pub const DENSITY_DEFAULT: &str = "100%";
/// FAVELA: the steps of [`Target::DrawScale`] (larpcity/larp PR #6574's).
const DRAW_SCALE: &[Choice] = &[
    c("20%", 0.20),
    c("30%", 0.30),
    c("40%", 0.40),
    c("50%", 0.50),
    c("60%", 0.60),
    c("70%", 0.70),
    c("80%", 0.80),
    c("90%", 0.90),
    c("100%", 1.00),
    c("110%", 1.10),
    c("120%", 1.20),
    c("130%", 1.30),
    c("140%", 1.40),
    c("150%", 1.50),
];
/// The title's own distances: [`DRAW_SCALE`]'s 100%.
pub const DRAW_SCALE_DEFAULT: &str = "100%";

const fn field(at: usize, kind: Kind) -> Target {
    Target::Field { at, kind }
}

const fn untested(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    at: usize,
    kind: Kind,
    choices: &'static [Choice],
    when: When,
) -> Setting {
    Setting { key, page: Page::Untested, label, about, target: field(at, kind), choices, when, env: None }
}

/// FAVELA (16/12): why an experiment waits for the next start.
pub const EXPERIMENT_WHEN: &str = "an experiment's switch is read once, before the title starts";

/// FAVELA (16/12, build de teste do dono): one experiment in measurement ([`Target::Experiment`]).
const fn experiment(key: &'static str, label: &'static str, about: &'static str, var: &'static str, value: &'static str) -> Setting {
    Setting {
        key,
        page: Page::Experiments,
        label,
        about,
        target: Target::Experiment(var, value),
        choices: SWITCH,
        when: When::Start(EXPERIMENT_WHEN),
        env: None,
    }
}

/// The key of the console's option, which `larp run` reads before the rest.
pub const CONSOLE_KEY: &str = "console";
/// FAVELA (13/12): the settings file's key of [`Target::PrepCpuLimit`].
pub const PREP_CPU_LIMIT_KEY: &str = "prep_cpu_limit";

/// The key of the option of the host's ray tracing, read as early.
pub const HOST_RT_KEY: &str = "host_rt";

/// The keys of AMD's Anti-Lag 2 and of its frame limit (the launcher
/// writes them: `anti_lag = on`, `anti_lag_max_fps = 60`).
pub const ANTI_LAG_KEY: &str = "anti_lag";

/// FAVELA: the key of the title's own first-person view (`first_person = off|on`, off by default;
/// `LARP_FIRST_PERSON` wins over the file).
pub const FIRST_PERSON_KEY: &str = "first_person";

/// FAVELA: the keys of the crowd's and the traffic's density
/// (`crowd_density = 50%`; `LARP_CROWD_DENSITY` and `LARP_TRAFFIC_DENSITY`
/// win over the file).
pub const CROWD_DENSITY_KEY: &str = "crowd_density";
pub const TRAFFIC_DENSITY_KEY: &str = "traffic_density";
/// FAVELA: the key of the one scale of the distances of detail
/// (`draw_scale = 50%`, [`Target::DrawScale`]; no variable). The launcher's
/// "Mundo e desempenho" writes `lod_scale` and `grass_lod` themselves, which
/// win over it.
pub const DRAW_SCALE_KEY: &str = "draw_scale";
/// FAVELA: the keys of the four fields of view (`fov_* = default|80..120`, the game's own by
/// default; `LARP_FOV_*` wins over the file), of the vehicle camera's auto-center
/// (`vehicle_auto_center = default|on|auto|off`) and of the cinema bars (`no_letterbox = off|on`).
pub const FOV_THIRD_ON_FOOT_KEY: &str = "fov_third_on_foot";
pub const FOV_THIRD_VEHICLE_KEY: &str = "fov_third_vehicle";
pub const FOV_FIRST_ON_FOOT_KEY: &str = "fov_first_on_foot";
pub const FOV_FIRST_VEHICLE_KEY: &str = "fov_first_vehicle";
pub const VEHICLE_AUTO_CENTER_KEY: &str = "vehicle_auto_center";
pub const NO_LETTERBOX_KEY: &str = "no_letterbox";
/// FAVELA (22/12): the row "Formato da tela" ([`Target::ScreenShape`]); no line of the file.
pub const SHAPE_KEY: &str = "screen_shape";
/// FAVELA (22/12): `hud_placement = edges|center`; `LARP_HUD_PLACEMENT` wins over the file.
pub const HUD_PLACEMENT_KEY: &str = "hud_placement";

/// FAVELA: why the cinema bars' option waits for the next start: its patch of the game's code is
/// made before the game runs, once (game code is not rewritten while it runs).
pub const NO_LETTERBOX_WHEN: When = When::Start("the game's code is changed before it runs, once, at start");

/// Horizontal degrees at 16:9 (larpcity/larp's choices); the default, the game's own (about 79
/// on foot in third person), is the narrowest: a choice never narrows the game's view.
const FOV: &[Choice] = &[
    c("80", 80.0),
    c("85", 85.0),
    c("90", 90.0),
    c("95", 95.0),
    c("100", 100.0),
    c("105", 105.0),
    c("110", 110.0),
    c("115", 115.0),
    c("120", 120.0),
];

const fn fov(key: &'static str, label: &'static str, about: &'static str, view: FovView, env: &'static str) -> Setting {
    Setting {
        key,
        page: Page::Picture,
        label,
        about,
        target: Target::Mechanic(Mechanic::Fov(view)),
        choices: FOV,
        when: When::Now,
        env: Some(env),
    }
}

/// FAVELA (22/12): why the rain of the wet weathers waits for a start where
/// its hook is not in the game yet (`larp_hle::rainfix::available`).
pub const RAIN_FIX_WHEN: &str = "the weather's hook goes into the game before it runs, once, at start";

/// FAVELA (19/12): why the camera's effects wait for the next start: the
/// title's programs are taken in with or without them once.
pub const CAMERA_WHEN: &str = "the game's programs are taken in with or without it once, at start";

/// FAVELA (19/12): one screen effect of the title's camera ([`Target::Camera`]).
const fn camera(key: &'static str, label: &'static str, about: &'static str, effect: CameraEffect, env: &'static str) -> Setting {
    Setting {
        key,
        page: Page::Picture,
        label,
        about,
        target: Target::Camera(effect),
        choices: SWITCH,
        when: match effect {
            CameraEffect::AimVignette => NO_LETTERBOX_WHEN,
            _ => When::Start(CAMERA_WHEN),
        },
        env: Some(env),
    }
}

/// FAVELA (19/12): one option of the frame counter's panel ([`Target::Overlay`]).
const fn overlay(
    key: &'static str,
    label: &'static str,
    about: &'static str,
    part: OverlayPart,
    choices: &'static [Choice],
    env: &'static str,
) -> Setting {
    Setting { key, page: Page::Picture, label, about, target: Target::Overlay(part), choices, when: When::Now, env: Some(env) }
}

/// FAVELA: the key of Frame Warp (`frame_warp = off|on`).
pub const FRAME_WARP_KEY: &str = "frame_warp";

/// FAVELA (14/12): the keys of the frame generator (`frame_generator =
/// dlss|fsr|xess`) and of Intel Xe Low Latency (`xell = on|off`, on by
/// default; the launcher's Jogar tab writes both too).
pub const FRAME_GENERATOR_KEY: &str = "frame_generator";
pub const XELL_KEY: &str = "xell";

/// FAVELA (14/12): XeSS Frame Generation is one choice in two lines, the
/// generator (`frame_generator = xess`) and the backend
/// (`frame_generation_backend = xess`, Intel's swap chain, made once at the
/// start): after `changed` (one of the two keys) became what the file now
/// says, the other line it takes along, as the launcher writes them: the
/// generator XeSS takes the backend to `xess`; another generator takes a
/// backend of XeSS's back to `ngx`; the backend `xess` takes the generator to
/// XeSS; another backend takes a generator of XeSS's back to its default
/// (`None`). `None` when the other line already agrees. The words as the
/// file has them (`None`: no line, or `default`).
pub fn xess_follow(changed: &str, generator: Option<&str>, backend: Option<&str>) -> Option<(&'static str, Option<&'static str>)> {
    let xess = |w: Option<&str>, number: &str| w.is_some_and(|w| w.trim().eq_ignore_ascii_case("xess") || w.trim() == number);
    // (the generator's number for XeSS is 3, the backend's 2; `xefg` the variable's other word)
    let generator_xess = xess(generator, "3");
    let backend_xess = xess(backend, "2") || backend.is_some_and(|w| w.trim().eq_ignore_ascii_case("xefg"));
    match changed {
        FRAME_GENERATOR_KEY if generator_xess && !backend_xess => Some((FRAME_GENERATION_BACKEND_KEY, Some("xess"))),
        FRAME_GENERATOR_KEY if !generator_xess && backend_xess => Some((FRAME_GENERATION_BACKEND_KEY, Some("ngx"))),
        FRAME_GENERATION_BACKEND_KEY if backend_xess && !generator_xess => Some((FRAME_GENERATOR_KEY, Some("xess"))),
        FRAME_GENERATION_BACKEND_KEY if !backend_xess && generator_xess => Some((FRAME_GENERATOR_KEY, None)),
        _ => None,
    }
}
pub const ANTI_LAG_MAX_FPS_KEY: &str = "anti_lag_max_fps";

/// FAVELA: the key of the display mode (`larp_gpu::display_mode`), and the key of the switch it
/// replaced (`borderless = on|off`), read as `display_mode` where the file has no line of that
/// (on borderless, off windowed).
pub const DISPLAY_MODE_KEY: &str = "display_mode";
pub const LEGACY_BORDERLESS_KEY: &str = "borderless";

/// FAVELA (13/12): the keys of HDR10 presentation (`hdr = off|on`, `hdr_max_nits = auto|400..4000`,
/// `hdr_paper_white = 80..500`; the launcher's Jogar tab writes them too), and why they wait for the
/// next start.
pub const HDR_KEY: &str = "hdr";
pub const HDR_MAX_NITS_KEY: &str = "hdr_max_nits";
pub const HDR_PAPER_WHITE_KEY: &str = "hdr_paper_white";
pub const HDR_WHEN: &str = "the swap chain is made HDR10 or SDR once, at start";

/// The peak luminances offered (auto: the display's own).
const HDR_MAX_NITS: &[Choice] = &[
    c("auto", 0.0),
    c("400", 400.0),
    c("600", 600.0),
    c("800", 800.0),
    c("1000", 1000.0),
    c("1500", 1500.0),
    c("2000", 2000.0),
    c("4000", 4000.0),
];

/// The interface brightnesses offered (150 the default).
const HDR_PAPER_WHITE: &[Choice] = &[
    c("80", 80.0),
    c("100", 100.0),
    c("120", 120.0),
    c("150", 150.0),
    c("200", 200.0),
    c("250", 250.0),
    c("300", 300.0),
    c("400", 400.0),
    c("500", 500.0),
];

/// FAVELA: the key of dynamic frame generation's target.
pub const FRAME_GENERATION_TARGET_KEY: &str = "frame_generation_target";

/// FAVELA: the key of the frame generation backend (`ngx`, `streamline` or,
/// from 14/12, `xess`), and why it waits for the next start.
pub const FRAME_GENERATION_BACKEND_KEY: &str = "frame_generation_backend";
pub const FRAME_GENERATION_BACKEND_WHEN: &str = "Streamline is loaded before the device is made, once, at start";

/// FAVELA: the key of DLSS 5's row, and why it waits for the next start.
pub const DLSS5_KEY: &str = "dlss5";
pub const DLSS5_WHEN: &str = "its feature is made with the upscaler's context, once, at start";

/// Why `reflection_quality` waits for the next start instead of the title's frame reset:
/// a crash (0x80000003) was reported after changing reflections during play. Ported from
/// vodka v0.7.0 (commit ad61e457, vodka issue #931), GPL-3.0: the choice is written at once
/// and the title takes it at the next start.
pub const REFLECTION_QUALITY_WHEN: &str = "a crash was reported after changing reflections during play";

/// When `rt_local_shadows` reaches the picture once its programs translate (larpcity
/// f6ce6b9): not at once, though the title takes the value while it runs. Its row keeps
/// [`When::Now`] while it is in [`HELD_WITH_RAYS_TOO`] (held at "low" at every start, so a
/// change waits for no start); this is its `when` from then on, and the reason wants a key of
/// its own in `file::localize_start_reason` (larp-hle) and the locales then. Where the hold is
/// released by its switch ([`RT_LOCAL_SHADOWS_HELD_ENV`]) the settings layer already takes
/// this for the row's (`promoted` in larp-hle), in English.
pub const RT_LOCAL_SHADOWS_WHEN: When =
    When::Start("the title takes the value while it runs, but draws with it only once its renderer's resources are made again");

/// The title's options that need rays, with the value each is held at while the host traces
/// none ([`HOST_RT_KEY`]): the least the title takes. What the settings file says of them
/// stays written, for when it does.
pub const HELD_WITHOUT_RAYS: &[(&str, &str)] = &[
    ("rt_lod_light_shadows", "off"),
    ("rt_dynamic_shadows", "off"),
    ("rt_local_shadows", "low"),
    ("rt_directional_shadows", "low"),
    // (FAVELA 22/12: the layer makes no structure without them. The title still sizes and calls
    // for them by this; that nothing else follows it is deduced, a photo is to show it. Until
    // then only a processor of few threads holds it by itself: `bvh_held_on` in larp-hle.)
    (BVH_QUALITY_KEY, "low"),
];

/// The quality of the title's ray-tracing structures, and the variable that holds it at its
/// least without the host's rays on any processor (`1`), or leaves it as chosen (`0`).
pub const BVH_QUALITY_KEY: &str = "bvh_quality";
pub const BVH_QUALITY_HELD_ENV: &str = "LARP_BVH_QUALITY_HELD";

/// Those of [`HELD_WITHOUT_RAYS`] held at the same value with the host's rays too. Local
/// lights' shadow mask: `shadowmask` `CS_TraceShadowRays_Full`, `_FullAdaptive`, `_Half`,
/// `_Quarter` and `_Eighth` (#07c93bfb77fecebb, #dbdbf36298727135, #002e93a6cc2aa355,
/// #0e64f14fae060d04, #96ccb14ef981fd85), which read a light's structure from the view heap.
///
/// The list was made on 07/12, when those programs did not translate ("a descriptor read only
/// as data": a dispatch of one was dropped and what it was to write stayed as it was). Since
/// 10/12 all five translate with ray queries (structures picked from the heap, `LARP_RT_HEAP`;
/// every preparation's log says `RT-HOST <hash>: N sites as host ray queries` of each), and the
/// hold stayed because nothing has run them in the game yet: no picture, no time on the card,
/// nothing on AMD's or Intel's cards. So it is released by a switch first
/// ([`RT_LOCAL_SHADOWS_HELD_ENV`], FAVELA 23/12), and emptied once pictures show the shadows.
pub const HELD_WITH_RAYS_TOO: &[&str] = &[RT_LOCAL_SHADOWS_KEY];

/// The local lights' ray shadows, and the variable that releases their hold with the host's
/// rays ([`HELD_WITH_RAYS_TOO`]): `0` or `off` gives the title what the settings say of them,
/// anything else (and unset) holds them at "low" as since 07/12. Read by the settings layer
/// (`rays_too_held` in larp-hle).
pub const RT_LOCAL_SHADOWS_KEY: &str = "rt_local_shadows";
pub const RT_LOCAL_SHADOWS_HELD_ENV: &str = "LARP_RT_LOCAL_SHADOWS_HELD";

/// FAVELA (18/12): the global illumination's key, the value given where no level is
/// asked for, and the variable of the hold: `1` gives [`GI_HELD_VALUE`] at most, as
/// from 18/12 to 23/12, when ultra showed blue artifacts on the owner's PC (speckles
/// and bands of blue/purple on ceilings, wooden walls and glass of a motel room;
/// report `noite-1712-gi-ultra-codigo-2026-12-18.md`). Unset since 0.6.28: ultra asked
/// for runs as ultra. The hold itself is the settings layer's (`held_gi_option` in
/// larp-hle): the file keeps what it says.
pub const GI_QUALITY_KEY: &str = "global_illumination_quality";
pub const GI_HELD_VALUE: &str = "high";
pub const GI_ULTRA_HELD_ENV: &str = "LARP_GI_ULTRA_HELD";

/// Every option, in the order of the file and the menu. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and the title's
/// HDR fields (HDR is the layer's own option, [`HDR_KEY`], which the title
/// learns of through `XDisplayTryEnableHdrMode`).
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "language",
        page: Page::Picture,
        label: "Language",
        about: "Display language for the menu, performance overlay and advisor: these change at once; the game's own texts and subtitles change at the next start.",
        target: Target::Language,
        choices: &[
            c("en", 0.0),
            c("de", 1.0),
            c("fr", 2.0),
            c("pl", 3.0),
            c("tr", 4.0),
            c("zh-CN", 5.0),
            c("zh-TW", 6.0),
            c("pt-BR", 7.0),
        ],
        when: When::Now,
        env: Some("LARP_LANGUAGE"),
    },
    Setting {
        key: CONSOLE_KEY,
        page: Page::Picture,
        label: "Console",
        about: "The console the game runs as. Series X: its full picture. Series S: lighter detail and less memory. The output size stays the one set in Resolution.",
        target: Target::Console,
        choices: &[c("series-x", 0.0), c("series-s", 1.0)],
        when: When::Start("the title asks which console it runs on once, at start"),
        env: Some("LARP_CONSOLE"),
    },
    Setting {
        key: HOST_RT_KEY,
        page: Page::Picture,
        label: "Ray Tracing",
        about: "How the game's rays are traced. RT Cores: the card's ray-tracing cores trace the rays of the sun shadows, the indirect light and the reflections, wherever a shader's rays can go to them; the log says which shaders' rays are emulated and why. Emulated: the console's own way, in the shaders, which finds nothing to trace yet. Off: no rays, and the options below wait. The first start with RT Cores makes some shaders again.",
        target: Target::HostRt,
        // (RT Cores is written `on`, the switch's word before: the launcher and an engine
        // before the three ways read `host_rt` as on/off; the menu shows it as RT Cores)
        choices: &[c("off", 0.0), c("emulated", 2.0), c("on", 1.0)],
        when: When::Start("the shaders are made with or without rays once, at start"),
        env: Some("LARP_HOST_RT"),
    },
    Setting {
        key: "fps_counter",
        page: Page::Picture,
        label: "FPS counter",
        about: "What the corner of the screen shows: off, simple (the frame rate and, with frame generation, the game's own in green), detailed (also the frame time, the 1% low and the card's and processor's use) or full (also frame generation, the resolutions, the upscaler, the memory and the graph). F9 changes it while you play, and the choice is kept for the next start.",
        target: Target::FpsCounter,
        // (the `small` of before is read as `simple`, `parse`)
        choices: &[c("off", 0.0), c("simple", 1.0), c("detailed", 2.0), c("full", 3.0)],
        when: When::Now,
        env: None,
    },
    // FAVELA (19/12): the counter's and F9's panel.
    overlay(
        "overlay_position",
        "Counter position",
        "The corner of the screen the frame counter and the F9 panel are in.",
        OverlayPart::Position,
        &[c("top_left", 0.0), c("top_right", 1.0), c("bottom_left", 2.0), c("bottom_right", 3.0)],
        "LARP_OVERLAY_POSITION",
    ),
    overlay(
        "overlay_opacity",
        "Panel opacity",
        "How opaque the ground of the F9 panel is. The text, the graph and the bars are always whole; the simple counter has no ground.",
        OverlayPart::Opacity,
        &[c("40%", 40.0), c("50%", 50.0), c("60%", 60.0), c("70%", 70.0), c("80%", 80.0), c("90%", 90.0), c("100%", 100.0)],
        "LARP_OVERLAY_OPACITY",
    ),
    overlay(
        "overlay_size",
        "Panel size",
        "The size of the frame counter and of the F9 panel. A panel that would not fit the screen is made smaller.",
        OverlayPart::Size,
        &[c("75%", 75.0), c("85%", 85.0), c("100%", 100.0), c("115%", 115.0), c("130%", 130.0), c("150%", 150.0)],
        "LARP_OVERLAY_SIZE",
    ),
    overlay(
        "overlay_graph",
        "F9 graph",
        "The frame-time graph of the F9 panel's full view: the last 12 seconds (the longest frame of each tenth of a second), the last 120 frames, or none. The lines across are 60 and 30 frames a second.",
        OverlayPart::Graph,
        &[c("off", 0.0), c("frames", 2.0), c("12s", 1.0)],
        "LARP_OVERLAY_GRAPH",
    ),
    // FAVELA (13/12): the user's limit on the processor while the shaders are prepared; also
    // the splash screen's button, which writes it here, and the launcher's.
    Setting {
        key: PREP_CPU_LIMIT_KEY,
        page: Page::Picture,
        label: "CPU use while preparing",
        about: "How much of the processor preparing the shaders may take (the first opening and after an update): 100% as fast as it can, 50% leaves half of the PC free (it takes longer). Also on the loading screen.",
        target: Target::PrepCpuLimit,
        choices: &[c("50%", 50.0), c("80%", 80.0), c("90%", 90.0), c("100%", 100.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: FIRST_PERSON_KEY,
        page: Page::Picture,
        label: "First-person view",
        about: "The game's own first-person camera, on foot and driving. Cutscenes and scripted cameras keep theirs and come back to first person by themselves. While on, the game's own First/Third person prompt (from the next start) switches the view for the session only. Off by default; off, nothing of it acts. Game build 1.0.2.1 only.",
        target: Target::FirstPerson,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FIRST_PERSON"),
    },
    fov(
        FOV_THIRD_ON_FOOT_KEY,
        "FOV: third person, on foot",
        "Width of the view behind the character on foot, in horizontal degrees at 16:9. Default: the game's own. Cutscenes, scripted cameras and a weapon's scope keep theirs; aiming is widened less. Game build 1.0.2.1 only.",
        FovView::ThirdOnFoot,
        "LARP_FOV_THIRD_ON_FOOT",
    ),
    fov(
        FOV_THIRD_VEHICLE_KEY,
        "FOV: third person, vehicle",
        "Width of the view behind a vehicle you are in, in horizontal degrees at 16:9. Default: the game's own. Game build 1.0.2.1 only.",
        FovView::ThirdVehicle,
        "LARP_FOV_THIRD_VEHICLE",
    ),
    fov(
        FOV_FIRST_ON_FOOT_KEY,
        "FOV: first person, on foot",
        "Width of the first-person view on foot (the First-person view row), in horizontal degrees at 16:9. Default: the game's own. Game build 1.0.2.1 only.",
        FovView::FirstOnFoot,
        "LARP_FOV_FIRST_ON_FOOT",
    ),
    fov(
        FOV_FIRST_VEHICLE_KEY,
        "FOV: first person, vehicle",
        "Width of the first-person view in a vehicle, in horizontal degrees at 16:9; getting in or out goes evenly from it to the on-foot one. Default: the game's own. Game build 1.0.2.1 only.",
        FovView::FirstVehicle,
        "LARP_FOV_FIRST_VEHICLE",
    ),
    Setting {
        key: VEHICLE_AUTO_CENTER_KEY,
        page: Page::Picture,
        label: "Vehicle camera auto-center",
        about: "Whether the camera swings back behind the vehicle by itself. On: the game's own. Auto: it waits while you turn it (mouse or right stick) and swings back 1.5 s after you let go. Off: it stays where you left it while you are in a vehicle. Game build 1.0.2.1 only.",
        target: Target::Mechanic(Mechanic::VehicleAutoCenter),
        choices: &[c("on", 0.0), c("auto", 1.0), c("off", 2.0)],
        when: When::Now,
        env: Some("LARP_VEHICLE_AUTO_CENTER"),
    },
    Setting {
        key: NO_LETTERBOX_KEY,
        page: Page::Picture,
        label: "No cinema bars",
        about: "Removes the black bars of cutscenes and of the idle camera: the scene that was behind them shows, not stretched. The intro's title cards are a movie with the bars in it and keep them. Takes effect at the next start. Game build 1.0.2.1 only.",
        target: Target::Mechanic(Mechanic::NoLetterbox),
        choices: SWITCH,
        when: NO_LETTERBOX_WHEN,
        env: Some("LARP_NO_LETTERBOX"),
    },
    Setting {
        key: CROWD_DENSITY_KEY,
        page: Page::Picture,
        label: "Crowd density",
        about: "How many people the game puts in the streets, as a part of its own: fewer cost less of the processor in busy places. At 100% (the default) it is the game's own and nothing of it acts. From another value at the start, it changes while you play. Game build 1.0.2.1 only.",
        target: Target::CrowdDensity,
        choices: DENSITY,
        when: When::Now,
        env: Some("LARP_CROWD_DENSITY"),
    },
    Setting {
        key: TRAFFIC_DENSITY_KEY,
        page: Page::Picture,
        label: "Traffic density",
        about: "How many cars the game puts on the roads and parks, as a part of its own: fewer cost less of the processor. At 100% (the default) it is the game's own and nothing of it acts. From another value at the start, it changes while you play. Game build 1.0.2.1 only.",
        target: Target::TrafficDensity,
        choices: DENSITY,
        when: When::Now,
        env: Some("LARP_TRAFFIC_DENSITY"),
    },
    Setting {
        key: DRAW_SCALE_KEY,
        page: Page::Picture,
        label: "Draw distance scale",
        about: "Scales the game's object and grass detail distances together. Below 100%, small objects are also culled sooner; above 100%, object and grass detail stay visible farther away. An object detail, grass detail or small object cull value set on its own wins over it for that one. At 100% (the default) the game's own values are unchanged.",
        target: Target::DrawScale,
        choices: DRAW_SCALE,
        when: When::Now,
        env: None,
    },
    Setting {
        key: SHAPE_KEY,
        page: Page::Picture,
        label: "Screen shape",
        about: "The shape of the picture: 16:9, 16:10, 21:9, 32:9, 3:2 or 4:3. Choosing one chooses the resolution of that shape that goes best with your monitor. In a shape that is not your monitor's the picture has black bars. Takes effect at the next start.",
        target: Target::ScreenShape,
        // (In the order of [`Shape::ALL`].)
        choices: &[c("16:9", 0.0), c("16:10", 1.0), c("21:9", 2.0), c("32:9", 3.0), c("3:2", 4.0), c("4:3", 5.0)],
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: None,
    },
    Setting {
        key: "resolution",
        page: Page::Picture,
        label: "Resolution",
        about: "Output size the title renders at: its window, its back buffers and the targets sized from the output (the render size is a part of it).",
        // video.resolutionFullscreen: frame_settings_fill_device_cfg copies
        // it into the device config and takes the mode of that size from
        // the title's own fixed list (these five sizes; one not in it
        // becomes a listed one there, while the frame resets take the
        // setting as it is). rdev_init makes the window and the back
        // buffers at the config's size, once; nothing makes the back
        // buffers again for a changed size. Sizes past the five (FAVELA:
        // the ultrawide ones, 13/12 the 16:10 ones and 1600x900, 22/12
        // 3:2, 4:3, 32:9 at 1080 and 5120x2160) are put
        // in that list's slot 1 by `apps/larp` (`ultrawide`, `hooks`
        // `ui_pool_for_resolution`) so the mode is the one asked for.
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &[
            c("5120x2160", size(5120, 2160)),
            c("5120x1440", size(5120, 1440)),
            c("3840x2400", size(3840, 2400)),
            c("3840x2160", size(3840, 2160)),
            c("3840x1600", size(3840, 1600)),
            c("3840x1080", size(3840, 1080)),
            c("3440x1440", size(3440, 1440)),
            c("2880x1920", size(2880, 1920)),
            c("2880x1800", size(2880, 1800)),
            c("2560x1600", size(2560, 1600)),
            c("2560x1440", size(2560, 1440)),
            c("2560x1080", size(2560, 1080)),
            c("2160x1440", size(2160, 1440)),
            c("1920x1200", size(1920, 1200)),
            c("1920x1080", size(1920, 1080)),
            c("1680x1050", size(1680, 1050)),
            c("1664x936", size(1664, 936)),
            c("1600x1200", size(1600, 1200)),
            c("1600x900", size(1600, 900)),
            c("1440x1080", size(1440, 1080)),
            c("1440x900", size(1440, 900)),
            c("1280x960", size(1280, 960)),
            c("1280x800", size(1280, 800)),
            c("1280x720", size(1280, 720)),
        ],
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: HUD_PLACEMENT_KEY,
        page: Page::Picture,
        label: "HUD position",
        about: "Where the HUD goes on a screen wider than 16:9 (21:9, 32:9). Edges: at the edges of the screen, the game's own. Center: inside the 16:9 in the middle, so it is not far from where you look. On 16:9 and narrower screens it changes nothing. Takes effect at the next start. Game build 1.0.2.1 only.",
        target: Target::Mechanic(Mechanic::HudPlacement),
        choices: &[c("edges", 0.0), c("center", 1.0)],
        when: NO_LETTERBOX_WHEN,
        env: Some("LARP_HUD_PLACEMENT"),
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock. Unlimited: the most the game itself offers, 144 (its menu's own top).",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply.
        // FAVELA (14/12, the user's request "limite de quadros deveria ter
        // ilimitado"): 120 and unlimited too. The host paces the title's
        // frames by the interval it asks for and nothing else
        // (`larp_gpu::frame`; its presents go at interval 0, tearing
        // allowed), so this cap is the only limiter there is. Unlimited is
        // the most the title's own record of the option allows
        // (frameRateLimit's imax, 144: analise-cgbj menu-jogo-seletores-0912):
        // a host clock run faster than the cap would run the game's clock
        // fast as well (its least step is one interval of the cap).
        target: field(0x660, Kind::U32),
        choices: &[c("30", 30.0), c("40", 40.0), c("60", 60.0), c("120", 120.0), c(FRAME_RATE_UNLIMITED, FRAME_RATE_MOST as f64)],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "What upscales the picture: NVIDIA DLSS, AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1) or Intel XeSS Super Resolution (XMX on Intel Arc, DP4a on other cards: dearer than DLSS on an RTX), in place of the title's own (off), which renders at two thirds of the output size, or at all of it with the mode Native (the game's TAA, no AI). XeSS needs Intel's libxess.dll from the launcher; without it, the upscaler chosen before answers.",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0), c("xess", 3.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size, each side as a part of the output's: native 1.0 (with the upscaler off the game's own TAA, under DLSS DLAA, under FSR Native AA; Series X only, needs the most VRAM), quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333, these to the nearest multiple of 16 pixels (native is the output size itself). With the upscaler off only Native changes the game's two thirds.",
        target: Target::UpscalerScale,
        choices: &[
            c("native", 1.0),
            c("high quality", 0.85),
            c("ultra quality", 0.77),
            c("fine quality", 0.72),
            c("quality", 2.0 / 3.0),
            c("balanced", 0.58),
            c("performance", 0.5),
            c("ultra performance", 1.0 / 3.0),
        ],
        when: When::Reset,
        env: Some("LARP_UPSCALER_SCALE"),
    },
    Setting {
        key: "upscaler_sharpening",
        page: Page::Picture,
        label: "Upscaler sharpening",
        about: "Sharpening of the upscaled picture: FSR's own under FSR, NVIDIA Image Scaling's under DLSS, none with the title's own upscaler. The title's own sharpening never runs with an upscaler.",
        target: Target::Sharpening,
        choices: &[
            c("off", 0.0),
            c("0.1", 0.1),
            c("0.2", 0.2),
            c("0.3", 0.3),
            c("0.4", 0.4),
            c("0.5", 0.5),
            c("0.6", 0.6),
            c("0.7", 0.7),
            c("0.8", 0.8),
            c("0.9", 0.9),
            c("1", 1.0),
        ],
        when: When::Now,
        env: Some("LARP_SHARPENING"),
    },
    // FAVELA: DLSS Ray Reconstruction (`larp_gpu::rr`), ported from
    // skuza-oss/vodka 779af6e4 (GPL-3.0), the port of larpcity/larp PR #930
    // (wh1te-rgb, Swaizhd). Off unless asked.
    Setting {
        key: "ray_reconstruction",
        page: Page::Picture,
        label: "Ray Reconstruction (experimental)",
        about: "DLSS Ray Reconstruction in place of DLSS Super Resolution: NVIDIA's denoiser and upscaler in one, fed with the game's G-buffer. Needs DLSS as the upscaler, an RTX card and nvngx_dlssd.dll in the DLSS folder. Costs GPU time and video memory; any frame it cannot take, Super Resolution upscales.",
        target: Target::RayReconstruction,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_DLSS_RR"),
    },
    Setting {
        key: "exposure",
        page: Page::Picture,
        label: "Exposure (EV)",
        about: "Live brightness offset in EV for the finished picture (-2.0 to +2.0 EV). Works immediately without restarting.",
        target: Target::Exposure,
        choices: &[
            c("-2.0", -2.0),
            c("-1.5", -1.5),
            c("-1.0", -1.0),
            c("-0.75", -0.75),
            c("-0.5", -0.5),
            c("-0.25", -0.25),
            c("0.0", 0.0),
            c("+0.25", 0.25),
            c("+0.5", 0.5),
            c("+0.75", 0.75),
            c("+1.0", 1.0),
            c("+1.5", 1.5),
            c("+2.0", 2.0),
        ],
        when: When::Now,
        env: Some("LARP_EXPOSURE"),
    },
    Setting {
        key: "ambient_light",
        page: Page::Picture,
        label: "FAVELA ambient light",
        about: "Light in the shade, worked out from the picture, where the game's rays bring none: dark rooms and blocks, skin, leaves. The number is its strength. With ray tracing on it only keeps the traced light within bounds.",
        target: Target::Ambient,
        choices: &[
            c("off", 0.0),
            c("0.6", 0.6),
            c("0.8", 0.8),
            c("1", 1.0),
            c("1.3", 1.3),
            c("1.6", 1.6),
            c("2", 2.0),
        ],
        when: When::Now,
        env: Some("LARP_AMBIENT"),
    },
    Setting {
        key: DISPLAY_MODE_KEY,
        page: Page::Picture,
        label: "Display mode",
        about: "Full screen: the whole monitor, over the taskbar. Borderless window: the same place, but other windows can stay over it. Windowed: a window with its frame. Default: what the launcher chose (full screen without it). Alt+Enter switches between the mode and a window.",
        target: Target::DisplayMode,
        // (the numbers are `larp_gpu::DisplayMode::value`'s; the words its own and the launcher's)
        choices: &[c("fullscreen", 0.0), c("borderless", 1.0), c("windowed", 2.0)],
        when: When::Now,
        // (none: the launcher's `LARP_DISPLAY_MODE` is the start's, and the menu still changes it)
        env: None,
    },
    // FAVELA (13/12): HDR10, as `LARP_HDR*` (`larp_gpu::hdr`); the launcher's Jogar tab too.
    Setting {
        key: HDR_KEY,
        page: Page::Picture,
        label: "HDR",
        about: "HDR10 picture: brighter highlights and deeper colour on an HDR monitor. Needs Windows HDR on (Settings > System > Display > Use HDR); with it off the game stays SDR. Takes effect at the next start.",
        target: Target::Hdr(HdrPart::Output),
        choices: SWITCH,
        when: When::Start(HDR_WHEN),
        // (none: `larp_gpu::hdr` reads `LARP_HDR` itself, which wins at the start; the launcher sends
        // the file's value, and the menu still changes the file)
        env: None,
    },
    Setting {
        key: HDR_MAX_NITS_KEY,
        page: Page::Picture,
        label: "HDR peak brightness (nits)",
        about: "The brightest the game's highlights go with HDR on, in nits. Auto: the monitor's own peak, as it reports it. Lower it if bright skies clip; raise it only up to what the monitor really reaches. Takes effect at the next start.",
        target: Target::Hdr(HdrPart::MaxNits),
        choices: HDR_MAX_NITS,
        when: When::Start(HDR_WHEN),
        // (none: `larp_gpu::hdr` reads `LARP_HDR_MAX_NITS` itself, which wins at the start; the launcher sends
        // the file's value, and the menu still changes the file)
        env: None,
    },
    Setting {
        key: HDR_PAPER_WHITE_KEY,
        page: Page::Picture,
        label: "HDR interface brightness (nits)",
        about: "How bright the HUD, menus and subtitles are with HDR on, in nits (150 by default). Raise it in a bright room, lower it in a dark one. Takes effect at the next start.",
        target: Target::Hdr(HdrPart::PaperWhite),
        choices: HDR_PAPER_WHITE,
        when: When::Start(HDR_WHEN),
        // (none: `larp_gpu::hdr` reads `LARP_HDR_PAPER_WHITE` itself, which wins at the start; the launcher sends
        // the file's value, and the menu still changes the file)
        env: None,
    },
    Setting {
        key: "frame_generation",
        page: Page::Picture,
        label: "Frame generation",
        about: "Pictures generated between the title's frames: one to five to each (2x to 6x, as far as the card gives: 5x and 6x need an RTX 50 and a recent driver; FSR makes one), or dynamic: as many as reach the target below. Dynamic NVIDIA is NVIDIA's own (Streamline backend, driver 595.41 or later; else ours). Needs DLSS or FSR upscaling.",
        target: Target::FrameGeneration,
        // (5x and 6x: 4 and 5 generated; dynamic, 100: `larp_gpu::dlssfg::DYNAMIC`;
        // dynamic_nvidia, 101: `larp_gpu::dlssfg::DYNAMIC_NVIDIA`. The words are the
        // file's and the launcher's: never renamed. 4 and 5 were the dynamic
        // ones until 5x and 6x, `larp_hle::settings::legacy_frame_generation`.)
        choices: &[
            c("off", 0.0),
            c("2x", 1.0),
            c("3x", 2.0),
            c("4x", 3.0),
            c("5x", 4.0),
            c("6x", 5.0),
            c("dynamic", 100.0),
            c("dynamic_nvidia", 101.0),
        ],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION"),
    },
    Setting {
        key: FRAME_GENERATION_TARGET_KEY,
        page: Page::Picture,
        label: "Dynamic target",
        about: "The frame rate dynamic frame generation aims at: the monitor's refresh, or a rate. It generates the fewest pictures that reach it, from what the game makes.",
        target: Target::FrameGenerationTarget,
        // (`LARP_FRAME_GENERATION_TARGET` takes any rate from 30 to 1000 too)
        choices: &[
            c("monitor", 0.0),
            c("30", 30.0),
            c("40", 40.0),
            c("45", 45.0),
            c("50", 50.0),
            c("60", 60.0),
            c("72", 72.0),
            c("75", 75.0),
            c("90", 90.0),
            c("100", 100.0),
            c("120", 120.0),
            c("144", 144.0),
            c("165", 165.0),
            c("170", 170.0),
            c("175", 175.0),
            c("180", 180.0),
            c("200", 200.0),
            c("240", 240.0),
            c("280", 280.0),
            c("300", 300.0),
            c("360", 360.0),
            c("480", 480.0),
            c("500", 500.0),
        ],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATION_TARGET"),
    },
    Setting {
        key: FRAME_GENERATOR_KEY,
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation, AMD FSR's, or Intel XeSS Frame Generation (2x on NVIDIA and AMD cards, up to 4x on Intel Arc; it goes with the backend xess, taken at the next start, with Intel's Xe Low Latency in place of Reflex and Anti-Lag 2). Each works with any upscaler of ours.",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("fsr", 2.0), c("xess", 3.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: FRAME_GENERATION_BACKEND_KEY,
        page: Page::Picture,
        label: "Frame generation backend",
        about: "How DLSS frame generation runs: the layer's own (ngx), or through NVIDIA Streamline, which alone gives NVIDIA's own Dynamic Multi Frame Generation (frame generation: dynamic_nvidia). Streamline paces the frames itself; FSR frame generation does not run with it. Or Intel XeSS Frame Generation (xess): Intel's swap chain generates and paces the frames itself, 2x on NVIDIA and AMD cards and up to 4x on Intel Arc, with Intel's Xe Low Latency in place of Reflex and Anti-Lag 2 (both stay off while it runs); needs Intel's libxess_fg.dll and libxell.dll from the launcher, else the frame generation chosen before runs.",
        target: Target::FrameGenerationBackend,
        choices: &[c("ngx", 0.0), c("streamline", 1.0), c("xess", 2.0)],
        when: When::Start(FRAME_GENERATION_BACKEND_WHEN),
        env: Some("LARP_FG_BACKEND"),
    },
    Setting {
        key: DLSS5_KEY,
        page: Page::Picture,
        label: "DLSS 5",
        about: "NVIDIA's neural rendering: a model that adds light and material detail to the finished frame, beside upscaling and frame generation. A quality mode, not a speed one: the pass takes time of its own on every frame. It needs a GeForce RTX 50, DLSS as the upscaler and NVIDIA's own model (nvngx_dlssnr.dll, signed by NVIDIA), which does not come with this program; the status line says what is missing. Taken at the next start.",
        target: Target::NeuralRendering,
        choices: SWITCH,
        when: When::Start(DLSS5_WHEN),
        env: Some("LARP_DLSS5"),
    },
    Setting {
        key: "reflex",
        page: Page::Picture,
        label: "NVIDIA Reflex",
        about: "The driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. Boost also holds the card at its highest clock. NVIDIA cards.",
        target: Target::Reflex,
        choices: &[c("off", 0.0), c("on", 1.0), c("boost", 2.0)],
        when: When::Now,
        env: Some("LARP_REFLEX"),
    },
    Setting {
        key: "reflex_sleep_limit",
        page: Page::Picture,
        label: "Reflex wait limit",
        about: "More frames a second in heavy scenes (up to 10 ms less a frame at 4K, measured) for 9 to 17 ms more delay on the pad. Reflex can hold the game back while the card stands empty: 15ms never lets it hold longer than that; auto does so only where the frame gets shorter. Needs NVIDIA Reflex on.",
        target: Target::ReflexSleepLimit,
        choices: &[c("off", 0.0), c("15ms", 15.0), c("auto", -1.0)],
        when: When::Now,
        env: Some("LARP_REFLEX_SLEEP_LIMIT"),
    },
    Setting {
        key: FRAME_WARP_KEY,
        page: Page::Picture,
        label: "Reflex 2 (Frame Warp, experimental)",
        about: "Experimental. At each present the picture is turned to where the newest mouse motion has moved the camera since the frame read its input, the interface kept as it is (native mouse camera only). Does not work with frame generation (it stays off while frame generation is on). Needs NVIDIA Reflex on, an NVIDIA card and NVIDIA's component (nvngx_latewarp.dll): where it is missing the driver is asked to download it, used at a later start. Only copies signed by NVIDIA are loaded.",
        target: Target::FrameWarp,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_FRAME_WARP"),
    },
    Setting {
        key: XELL_KEY,
        page: Page::Picture,
        label: "Intel XeLL (low latency)",
        about: "Intel's Xe Low Latency: the game's frame starts as late as the card can take it, so what the pad does shows sooner. It runs with XeSS Frame Generation (frame generator XeSS), in place of NVIDIA Reflex and AMD Anti-Lag 2, which stay off then. While XeSS generates frames it stays on whatever is chosen here: Intel's library generates only with it. Off counts while XeSS generates none.",
        target: Target::Xell,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_XELL"),
    },
    Setting {
        key: ANTI_LAG_KEY,
        page: Page::Picture,
        label: "AMD Anti-Lag 2",
        about: "AMD's driver starts each frame's game tick as late as the card can take the frame, so what the pad does shows sooner. AMD Radeon RX 5000 and newer, Adrenalin 24.7.1 or later. With NVIDIA Reflex on too, Reflex runs on NVIDIA cards and Anti-Lag 2 on AMD ones.",
        target: Target::AntiLag,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_ANTI_LAG"),
    },
    Setting {
        key: ANTI_LAG_MAX_FPS_KEY,
        page: Page::Picture,
        label: "Anti-Lag 2 frame limit",
        about: "A frame rate AMD's driver holds the game under while Anti-Lag 2 is on. Off: no limit.",
        target: Target::AntiLagMaxFps,
        choices: &[
            c("off", 0.0),
            c("30", 30.0),
            c("40", 40.0),
            c("45", 45.0),
            c("60", 60.0),
            c("72", 72.0),
            c("90", 90.0),
            c("120", 120.0),
            c("144", 144.0),
            c("165", 165.0),
            c("240", 240.0),
        ],
        when: When::Now,
        env: Some("LARP_ANTI_LAG_MAX_FPS"),
    },
    Setting {
        key: "texture_detail",
        page: Page::Picture,
        label: "Texture detail",
        about: "Streamed textures one or two levels coarser than the title asks for, at every distance: each level down takes about three quarters off the nearest textures' memory on the card. For a card whose memory fills (the VRAM row of the panel, F9).",
        target: Target::TextureDetail,
        choices: &[c("full", 0.0), c("1 level down", 1.0), c("2 levels down", 2.0)],
        when: When::Now,
        env: Some("LARP_TEXTURE_DETAIL"),
    },
    // FAVELA (19/12)
    Setting {
        key: "vram_trim",
        page: Page::Picture,
        label: "Trim the card's memory",
        about: "When the game uses more of the card's memory than Windows gives it, the engine lets go of what it only keeps to save work (textures no longer on screen). No texture you see changes. Off by default: without it the same cache is given up little by little.",
        target: Target::VramTrim,
        choices: SWITCH,
        when: When::Now,
        env: Some("LARP_VRAM_TRIM"),
    },
    // FAVELA (22/12)
    Setting {
        key: "rain_fix",
        page: Page::Picture,
        label: "Rain in the season's wet weathers",
        about: "In the free roam some of the season's wet weathers bring no falling rain: on, it falls in them too. Missions and cutscenes stay as they are. The game's version 1.0.2.1 only.",
        target: Target::RainFix,
        choices: SWITCH,
        when: When::Start(RAIN_FIX_WHEN),
        env: Some("LARP_RAIN_FIX"),
    },
    Setting {
        key: "scaling_mode",
        page: Page::Picture,
        label: "Render scale (title's)",
        about: "The title's own render size as a part of the output size; while DLSS or FSR upscales its size is used instead.",
        // advancedGraphics.scalingMode: frame_render_ratio_by_mode_q.
        target: field(0x594, Kind::I32),
        choices: &[
            c("1/1", 0.0),
            c("1/2", 1.0),
            c("2/3", 2.0),
            c("3/4", 3.0),
            c("4/5", 4.0),
            c("5/6", 5.0),
            c("7/8", 6.0),
            c("9/10", 7.0),
            c("11/12", 8.0),
            c("14/15", 9.0),
            c("29/30", 10.0),
        ],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "taa",
        page: Page::Picture,
        label: "Temporal anti-aliasing",
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on (1 is the title's default; automatically 0 when DLSS, FSR, or DittoSR is active unless overridden here or by LARP_KEEP_GAME_TAA=1 or LARP_KEEP_GAME_TAA_BELOW).",
        // graphics.taa: frame_settings_apply_sharpen_taa_fsr (> 0, == 1).
        target: field(0x4CC, Kind::I32),
        choices: &[c("0", 0.0), c("1", 1.0), c("2", 2.0)],
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur",
        page: Page::Picture,
        label: "Motion blur",
        about: "The title's motion blur.",
        // advancedGraphics.motionBlur: frame_settings_apply_motion_blur.
        target: field(0x56C, Kind::Bool),
        choices: SWITCH,
        when: When::Reset,
        env: None,
    },
    Setting {
        key: "motion_blur_limit",
        page: Page::Picture,
        label: "Motion blur limit",
        about: "Longest blur, the limit of the motion blur's length (the title's default is 16).",
        // advancedGraphics.motionBlurLimit: read every frame by
        // frame_settings_apply_motion_blur.
        target: field(0x570, Kind::F32),
        choices: &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0)],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "motion_blur_scale",
        page: Page::Picture,
        label: "Motion blur scale",
        about: "Strength of the motion blur, a factor on its length (the title's default is 1).",
        target: field(0x574, Kind::F32),
        choices: &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0)],
        when: When::Now,
        env: None,
    },
    // FAVELA (19/12): the camera's screen effects, each the game's own unless left out.
    camera(
        "vignette",
        "Vignette",
        "The darker corners of the picture. Off: the corners keep their brightness.",
        CameraEffect::Vignette,
        "LARP_VIGNETTE",
    ),
    camera(
        "aim_vignette",
        "Aiming and speed vignette",
        "The darker border while aiming or moving very fast. Off: it does not come, and the brightness does not follow the aim either. Game build 1.0.2.1 only.",
        CameraEffect::AimVignette,
        "LARP_AIM_VIGNETTE",
    ),
    camera(
        "dark_edges",
        "Dark screen edges",
        "The shade at the top, the bottom and the sides of the picture, strongest at night. Off: the picture is even. If square blocks show, turn it back on.",
        CameraEffect::DarkEdges,
        "LARP_DARK_EDGES",
    ),
    camera(
        "heat_haze",
        "Heat haze",
        "The shimmer of hot air over the asphalt, engines and fire. Off: the air is still; fog and sky stay.",
        CameraEffect::HeatHaze,
        "LARP_HEAT_HAZE",
    ),
    camera(
        "depth_of_field",
        "Depth of field",
        "The blur of what is out of focus (far scenery, cutscenes, the phone's camera). Off: everything is sharp.",
        CameraEffect::DepthOfField,
        "LARP_DEPTH_OF_FIELD",
    ),
    Setting {
        key: "gamma",
        page: Page::Picture,
        label: "Gamma",
        about: "The picture's gamma, 2.4 at the title's default of 15 (gamma x 0.0533 + 1.6).",
        // graphics.gamma: frame_render_settings_init_q at the renderer's
        // start, and frame_settings_listener_gamma_q, a listener of the
        // settings manager's, at every apply that changes it.
        target: field(0x490, Kind::U32),
        choices: &[
            c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("5", 5.0), c("6", 6.0), c("7", 7.0),
            c("8", 8.0), c("9", 9.0), c("10", 10.0), c("11", 11.0), c("12", 12.0), c("13", 13.0), c("14", 14.0),
            c("15", 15.0), c("16", 16.0), c("17", 17.0), c("18", 18.0), c("19", 19.0), c("20", 20.0), c("21", 21.0),
            c("22", 22.0), c("23", 23.0), c("24", 24.0), c("25", 25.0), c("26", 26.0), c("27", 27.0), c("28", 28.0),
            c("29", 29.0), c("30", 30.0),
        ],
        when: When::Now,
        env: None,
    },
    Setting {
        key: "sync_interval",
        page: Page::Picture,
        label: "Sync interval",
        about: "Display refreshes a frame; it sets the frame rate only while the frame-rate cap is 0.",
        // video.vSync: frame_settings_target_fps.
        target: field(0x664, Kind::U32),
        choices: &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)],
        when: When::Reset,
        env: None,
    },
    untested("desired_fps", "Desired frame rate", "A frame rate the title keeps beside the cap; no reader of it was found.", 0x49c, Kind::U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)], When::Now),
    untested("directional_shadow_quality", "Sun shadow quality", "Quality of the sun's shadows.", 0x4a0, Kind::I32, QUALITY, When::Reset),
    untested("global_illumination_quality", "Global illumination quality", "Quality of the global illumination.", 0x4a8, Kind::I32, QUALITY, When::Reset),
    untested("graphics_quality_preset", "Graphics quality preset", "The title's graphics preset number; no reader of it was found.", 0x4ac, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("lighting_quality", "Lighting quality", "Quality of the lighting.", 0x4b4, Kind::I32, QUALITY, When::Now),
    untested("local_shadow_quality", "Local shadow quality", "Quality of the shadows of local lights.", 0x4b8, Kind::I32, QUALITY, When::Reset),
    untested("mirror_quality", "Mirror quality", "Quality of mirror reflections.", 0x4bc, Kind::I32, QUALITY, When::Reset),
    untested("particle_quality", "Particle quality", "Quality of particles.", 0x4c0, Kind::I32, QUALITY, When::Now),
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Start(REFLECTION_QUALITY_WHEN)),
    untested("subsurface_scatter_quality", "Subsurface scattering", "Quality of subsurface scattering (skin and the like).", 0x4c8, Kind::I32, QUALITY, When::Reset),
    untested("tessellation", "Tessellation", "Tessellation level.", 0x4d0, Kind::I32, QUALITY, When::Now),
    untested("texture_quality", "Texture quality", "Texture quality; no reader of it was found.", 0x4d4, Kind::I32, QUALITY, When::Now),
    untested("volumetrics_quality", "Volumetrics quality", "Quality of volumetric effects (fog, light shafts).", 0x4d8, Kind::I32, QUALITY, When::Now),
    untested("water_quality", "Water quality", "Quality of water.", 0x4dc, Kind::I32, QUALITY, When::Now),
    untested("async_compute_enabled", "Asynchronous compute", "Lets the title run work on its asynchronous compute queue.", 0x4f0, Kind::Bool, SWITCH, When::Now),
    untested("alpha_transmission", "Light through thin surfaces", "Quality of light through thin surfaces (leaves, cloth).", 0x4f4, Kind::I32, QUALITY, When::Now),
    untested("bvh_quality", "Ray-tracing structure quality", "Quality of the ray-tracing structures.", 0x4f8, Kind::I32, QUALITY, When::Now),
    untested("damage_models_enabled", "Damage models", "Damage models of vehicles and objects.", 0x4fc, Kind::Bool, SWITCH, When::Now),
    untested("decal_quality", "Decal quality", "Quality of decals.", 0x500, Kind::I32, QUALITY, When::Now),
    untested("decoration_resolution_shift", "Decoration texture shift", "Resolution of decoration textures, as a power-of-two shift down.", 0x504, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Reset),
    untested("deepsurface_quality", "Deep surface quality", "Quality of deep surfaces (snow, mud, sand that deforms).", 0x508, Kind::I32, QUALITY, When::Reset),
    untested("directional_screen_space_shadow_quality", "Sun screen-space shadows", "Quality of the sun's screen-space shadows.", 0x50c, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("fur_display_quality", "Fur display quality", "Quality of fur.", 0x514, Kind::I32, QUALITY, When::Now),
    untested("grass_lod", "Grass detail distance", "Distance scale of grass detail.", 0x518, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("hair_gpu_memory_budget", "Hair memory budget", "Memory budget of hair on the card.", 0x51c, Kind::I32, QUALITY, When::Now),
    untested("hair_simulation_quality", "Hair simulation quality", "Quality of the hair simulation.", 0x520, Kind::I32, QUALITY, When::Now),
    untested("lod_scale", "Object detail distance", "Distance scale of object detail.", 0x524, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_global", "Texture distance, all", "Texture detail distance scale, all textures.", 0x528, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_mat_high", "Texture distance, high mat.", "Texture detail distance scale, high-detail materials.", 0x52c, Kind::F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("tex_lod_scale_mat_med", "Texture distance, medium mat.", "Texture detail distance scale, medium-detail materials.", 0x530, Kind::F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)], When::Now),
    untested("tex_lod_scale_mat_low", "Texture distance, low mat.", "Texture detail distance scale, low-detail materials.", 0x534, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_buildings", "Texture distance, buildings", "Texture detail distance scale, buildings.", 0x538, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_objects", "Texture distance, objects", "Texture detail distance scale, objects.", 0x53c, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_hd", "Texture distance, HD models", "Texture detail distance scale, high-detail models.", 0x540, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_orphan_hd", "Texture distance, lone HD", "Texture detail distance scale, high-detail models without a parent.", 0x544, Kind::F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("tex_lod_scale_lod", "Texture distance, distant", "Texture detail distance scale, distant models.", 0x548, Kind::F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("tex_lod_scale_slod1", "Texture distance, far 1", "Texture detail distance scale, far models, level 1.", 0x54c, Kind::F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)], When::Now),
    untested("tex_lod_scale_slod2", "Texture distance, far 2", "Texture detail distance scale, far models, level 2.", 0x550, Kind::F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)], When::Now),
    untested("tex_lod_scale_slod3", "Texture distance, far 3", "Texture detail distance scale, far models, level 3.", 0x554, Kind::F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)], When::Now),
    untested("tex_lod_scale_slod4", "Texture distance, far 4", "Texture detail distance scale, far models, level 4.", 0x558, Kind::F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)], When::Now),
    untested("small_cull_threshold", "Small object cull size", "Size under which small objects are not drawn.", 0x55c, Kind::F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)], When::Now),
    untested("max_tex_upgrades_per_frame", "Texture upgrades a frame", "Texture detail upgrades the streamer makes a frame at most.", 0x560, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)], When::Now),
    untested("texture_streaming_quality", "Texture streaming quality", "Quality of texture streaming.", 0x564, Kind::I32, QUALITY, When::Now),
    untested("lens_flares_screen_res_div_exponent", "Lens flare resolution shift", "Resolution of lens flares, as a power-of-two division of the screen.", 0x568, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)], When::Now),
    untested("ped_max_texture_quality", "People texture limit", "Highest texture quality of people.", 0x57c, Kind::I32, QUALITY, When::Now),
    untested("ped_prop_max_texture_quality", "People props texture limit", "Highest texture quality of people's props.", 0x580, Kind::I32, QUALITY, When::Now),
    untested("pom_quality", "Parallax occlusion quality", "Quality of parallax occlusion mapping.", 0x584, Kind::I32, QUALITY, When::Now),
    untested("rt_directional_shadows", "Ray-traced sun shadows", "Ray-traced shadows of the sun.", 0x588, Kind::I32, QUALITY, When::Now),
    // Upstream (larpcity f6ce6b9): When::Start, not When::Now: the title's
    // set takes the field (it is not on the title's restart list, so no
    // frame reset is asked for), but the picture keeps the old level until
    // the renderer's resources are made again. Seen on an RTX 5080: ultra
    // set in the menu left the shadows as they were, ultra from the start
    // drew them blocky.
    // FAVELA: When::Now while the option is in HELD_WITH_RAYS_TOO: the title
    // gets "low" at every start whatever the file says, so a change waits for
    // no start, and When::Start would have the F10 menu count it as waiting,
    // offer a restart that changes nothing and hide why it stays at low. It
    // becomes RT_LOCAL_SHADOWS_WHEN when it leaves that list
    // (when_tests::ray_traced_local_shadows_wait_for_a_start_only_once_free).
    untested("rt_local_shadows", "Ray-traced local shadows", "Ray-traced shadows of local lights.", 0x58c, Kind::I32, QUALITY, When::Now),
    untested("rt_lod_light_shadows", "Ray-traced distant lights", "Ray-traced shadows of distant lights.", 0x590, Kind::Bool, SWITCH, When::Now),
    untested("rt_dynamic_shadows", "Ray-traced moving shadows", "Ray-traced shadows of moving objects.", 0x591, Kind::Bool, SWITCH, When::Now),
    untested("shadow_alpha_shadow_quality", "See-through shadow quality", "Quality of shadows of see-through surfaces.", 0x59c, Kind::I32, QUALITY, When::Now),
    untested("shadow_alpha_tinted_shadows", "Tinted see-through shadows", "Tinted shadows of see-through surfaces.", 0x5a0, Kind::Bool, SWITCH, When::Now),
    untested("shadow_grass_shadows", "Grass shadows", "Quality of grass shadows.", 0x5a4, Kind::I32, QUALITY, When::Now),
    untested("shadow_long_shadows", "Long shadows", "Long shadows.", 0x5a8, Kind::Bool, SWITCH, When::Now),
    untested("shadow_particle_shadows", "Particle shadows", "Shadows of particles.", 0x5a9, Kind::Bool, SWITCH, When::Now),
    untested("shadow_soft_shadows", "Soft shadows", "Soft shadows.", 0x5ac, Kind::I32, QUALITY, When::Reset),
    untested("sharpen_intensity", "Sharpening strength (adv.)", "A second sharpening strength, of the advanced part; no reader of it was found.", 0x5b4, Kind::F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)], When::Now),
    untested("ssro_sample_count", "Screen-space samples", "Samples of the screen-space reflection and occlusion.", 0x5b8, Kind::I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)], When::Now),
    untested("transfer_queues_enabled", "Transfer queues", "Lets the title use its transfer queues.", 0x5c4, Kind::Bool, SWITCH, When::Now),
    untested("tree_quality", "Tree quality", "Quality of trees.", 0x5c8, Kind::I32, QUALITY, When::Now),
    untested("tree_tessellation_enabled", "Tree tessellation", "Tessellation of trees.", 0x5cc, Kind::Bool, SWITCH, When::Now),
    untested("imposter_quality", "Imposter quality", "Quality of imposters (flat stand-ins for distant objects).", 0x5d0, Kind::I32, QUALITY, When::Now),
    untested("vehicle_lod_bias", "Vehicle detail bias", "Detail bias of vehicles.", 0x5d4, Kind::F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    untested("vehicle_max_texture_quality", "Vehicle texture limit", "Highest texture quality of vehicles.", 0x5d8, Kind::I32, QUALITY, When::Now),
    untested("vehicle_hd_count", "High-detail vehicles", "Vehicles in high detail at once.", 0x5dc, Kind::I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)], When::Now),
    untested("volumetrics_lighting_quality", "Volumetric lighting quality", "Quality of the lighting of volumetric effects.", 0x5e0, Kind::I32, QUALITY, When::Reset),
    untested("volumetrics_raymarch_resolution_unclamped", "Volumetric full resolution", "Ray marching of volumetric effects at an unclamped resolution.", 0x5e8, Kind::Bool, SWITCH, When::Reset),
    untested("water_lighting_quality", "Water lighting quality", "Quality of the lighting of water.", 0x5ec, Kind::I32, QUALITY, When::Reset),
    untested("water_reflection_res_x", "Water reflection width", "Width of the water reflection.", 0x5f0, Kind::I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)], When::Now),
    untested("water_reflection_res_y", "Water reflection height", "Height of the water reflection.", 0x5f4, Kind::I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)], When::Now),
    untested("water_reflection_ssr", "Water screen-space reflection", "Screen-space reflections on water.", 0x5f8, Kind::Bool, SWITCH, When::Now),
    untested("water_simulation_quality", "Water simulation quality", "Quality of the water simulation.", 0x604, Kind::I32, QUALITY, When::Reset),
    untested("water_surface_wave_sim_quality", "Water wave simulation", "Quality of the water surface wave simulation.", 0x608, Kind::I32, QUALITY, When::Now),
    untested("water_tessellation_quality", "Water tessellation", "Tessellation of water.", 0x60c, Kind::I32, QUALITY, When::Now),
    untested("weapon_max_texture_quality", "Weapon texture limit", "Highest texture quality of weapons.", 0x610, Kind::I32, QUALITY, When::Now),
    untested("world_height_shadow_quality", "Height-map shadow quality", "Quality of the world height-map shadows.", 0x614, Kind::F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)], When::Now),
    untested("map_msaa", "Map multisampling", "Multisampling of the map.", 0x618, Kind::Bool, SWITCH, When::Now),
    untested("vrs_enabled", "Variable-rate shading", "Variable-rate shading.", 0x619, Kind::Bool, SWITCH, When::Now),
    untested("timecycle_quality", "Time-of-day quality", "Quality of the time-of-day effects.", 0x61c, Kind::I32, QUALITY, When::Now),
    untested("manual_mip_bias", "Texture level bias", "Texture level bias added by hand (below 0 sharper, above 0 blurrier).", 0x620, Kind::F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)], When::Now),
    // FAVELA (16/12, build de teste do dono): the experiments in measurement, each off by default
    // and at the next start (`larp_hle::settings::apply_experiments`), on the Desempenho tab.
    experiment("exp_list_word_root_off", "Experimento: desligar a T2 list word na raiz", "A T2 (LARP_LIST_WORD_ROOT: a list word lida em lugar fixo vira root constant, menos leituras de tabela) vem LIGADA nesta build. Ligar esta linha a DESLIGA (LARP_LIST_WORD_ROOT=0). Com INLINE_SHIFTS ligado ela já se desliga sozinha (as duas ainda não se juntam).", "LARP_LIST_WORD_ROOT", "0"),
    experiment("exp_inline_shifts", "Experimento: shifts embutidos", "Em medição. LARP_INLINE_SHIFTS (lote dos forks): o deslocamento da tabela vai na própria palavra, uma leitura a menos por recurso.", "LARP_INLINE_SHIFTS", "1"),
    experiment("exp_legacy_denom_floor", "Experimento: piso do denominador legado", "Em medição. LARP_LEGACY_DENOM_FLOOR (lote dos forks): divisão legada com piso no denominador, menos instruções.", "LARP_LEGACY_DENOM_FLOOR", "1"),
    experiment("exp_discard_zero", "Experimento: zerar o que o jogo descarta", "Correção de imagem, sem prova ainda. LARP_DISCARD_ZERO (lote dos forks): a textura que o jogo descarta inteira e depois só escreve em parte é zerada, como no console (quadradinhos brancos no vidro dos carros). Custa uma cópia por descarte.", "LARP_DISCARD_ZERO", "1"),
    experiment("exp_fast_commit", "Experimento: commit rápido de pipelines", "Em medição. LARP_FAST_COMMIT (lote dos forks): o carregamento do mundo para de consultar pipelines quando a resposta já não muda (menos CPU).", "LARP_FAST_COMMIT", "1"),
    experiment("exp_rq_branch", "Experimento: RayQuery com desvio", "Desligado nesta build: na pilha ele CUSTOU +2,2 ms (decomposição de 17/12), apesar de −1,23 ms sozinho. Fica de fora até a causa ser achada. Ligar esta linha o liga (LARP_RQ_BRANCH=1), só para comparar.", "LARP_RQ_BRANCH", "1"),
    experiment("exp_mesh_counts", "Experimento: contagens exatas dos mesh", "Em medição. LARP_MESH_COUNTS=exact: o mesh shader declara as contagens exatas de vértices e primitivas.", "LARP_MESH_COUNTS", "exact"),
    experiment("exp_tlas_fast_trace_off", "Experimento: desligar a TLAS para traçado rápido", "A TLAS para traçado rápido (a estrutura de topo do RT feita para traçar rápido) vem LIGADA nesta build. Ligar esta linha a DESLIGA (LARP_TLAS_FAST_TRACE=0).", "LARP_TLAS_FAST_TRACE", "0"),
    experiment("exp_clzero_shared_off", "Experimento: desligar as regiões compartilhadas do clzero", "As regiões graváveis compartilhadas entre threads na emulação do clzero (fc4: −1,08 ms, quadro 512 igual) vêm LIGADAS nesta build. Ligar esta linha as DESLIGA (LARP_CLZERO_SHARED_REGIONS=0).", "LARP_CLZERO_SHARED_REGIONS", "0"),
    experiment("exp_blas_static_fast_trace_off", "Experimento: desligar a BLAS estática para traçado rápido", "A BLAS estática para traçado rápido (as estruturas de baixo que o jogo nunca atualiza feitas para traçar rápido) vem LIGADA nesta build. Ligar esta linha a DESLIGA (LARP_BLAS_STATIC_FAST_TRACE=0).", "LARP_BLAS_STATIC_FAST_TRACE", "0"),
    experiment("exp_blas_tlas_barrier_off", "Experimento: tirar a barreira BLAS→TLAS", "Correção de exatidão LIGADA nesta build. Ligar esta linha a DESLIGA (LARP_RT_BLAS_TLAS_BARRIER=0), só para comparar.", "LARP_RT_BLAS_TLAS_BARRIER", "0"),
    experiment("exp_fp16_safe", "Experimento: FP16 modo seguro", "Em medição. LARP_NATIVE_FP16_SAFE: o FP16 nativo só onde o resultado é o exato (FMA, rcp, sqrt e NaN pelo caminho exato).", "LARP_NATIVE_FP16_SAFE", "1"),
    experiment("exp_fp16_off", "Experimento: desligar o FP16 por programa", "O FP16 por programa (−1,27 ms, quadro igual) vem LIGADO nesta build. Ligar esta linha o DESLIGA (LARP_NATIVE_FP16_PROGRAMS=0), para comparar.", "LARP_NATIVE_FP16_PROGRAMS", "0"),
    experiment("exp_wait_merge", "Experimento: juntar esperas", "Em medição. LARP_WAIT_MERGE: esperas globais do jogo seguradas até o próximo trabalho (menos barreiras).", "LARP_WAIT_MERGE", "1"),
    experiment("exp_ps_helper_exit", "Experimento: tela cheia sem lanes auxiliares", "Em medição. LARP_PS_HELPER_EXIT=familia: nos 6 shaders da luz por tiles, as lanes auxiliares saem na entrada (laço de luzes uniforme).", "LARP_PS_HELPER_EXIT", "familia"),
    experiment("exp_fold_cache", "Experimento: cache da vegetação dobrada", "Em medição. LARP_FOLD_CACHE_PROGRAMS=vegetacao: os mesh da vegetação calculam uma vez o que cada passada repete (−8 a −17 % de executado nesses shaders).", "LARP_FOLD_CACHE_PROGRAMS", "vegetacao"),
    experiment("exp_legacy_kpos", "Experimento: produto legado por constante", "Em medição. LARP_LEGACY_KPOS=familia: produto legado por constante positiva sem a guarda (bit a bit igual; ganho pequeno).", "LARP_LEGACY_KPOS", "familia"),
    experiment("exp_dlss_recovery", "Experimento: M3 saída bilinear se o DLSS falhar", "Correção de fidelidade, sem prova ainda. LARP_DLSS_RECOVERY (Kelvaroq M3): quadro que o DLSS não avalia vira a cor nativa ampliada por bilinear, em vez de imagem velha.", "LARP_DLSS_RECOVERY", "1"),
    experiment("exp_dlss_mask_check", "Experimento: M4 máscara reativa do DLSS", "Correção de fidelidade, sem prova ainda. LARP_DLSS_MASK_CHECK (Kelvaroq M4): a máscara reativa só vai ao Ray Reconstruction quando o NGX consegue lê-la.", "LARP_DLSS_MASK_CHECK", "1"),
    experiment("exp_hdr_linear_ui", "Experimento: M1 interface em luz linear no HDR", "Correção de fidelidade, sem prova ainda. LARP_HDR_LINEAR_UI (Kelvaroq M1): no HDR10 com plano de interface, a interface é composta sobre a cena em luz linear.", "LARP_HDR_LINEAR_UI", "1"),
    experiment("exp_hdr_metadata", "Experimento: M2 metadados HDR do monitor", "Correção de fidelidade, sem prova ainda. LARP_HDR_METADATA (Kelvaroq M2): SetHDRMetaData(HDR10) e a saída do monitor depois de SetColorSpace1.", "LARP_HDR_METADATA", "1"),
    experiment("exp_d16_bias", "Experimento: sombra dos faróis na escala certa", "Correção de fidelidade, sem prova ainda. LARP_D16_BIAS (Beer, larp-more-better 0.8.1): o desvio de profundidade das sombras de 16 bits do jogo multiplicado por 256, para valer o mesmo na nossa profundidade de 24 bits.", "LARP_D16_BIAS", "1"),
    experiment("exp_frame_pacing", "Even frame intervals", "Option, not measured. LARP_FRAME_PACING=1 (VODKA 0.9.0, @MiB119): the title's blocking wait for the flip held to an even interval; stands aside with frame generation.", "LARP_FRAME_PACING", "1"),
    experiment("exp_secondary_mip_bias", "Sharper textures with an upscaler", "Option, not measured. LARP_SECONDARY_MIP_BIAS=1 (VODKA 0.9.0, ilovetoscam): the texture level bias the title gives its upscaler.", "LARP_SECONDARY_MIP_BIAS", "1"),
    experiment("exp_aniso_16", "Anisotropic filtering at 16x", "Option, not measured. LARP_ANISO_16=1 (VODKA 0.9.0, larp-more-better).", "LARP_ANISO_16", "1"),
    experiment("exp_full_reflections", "Ray-traced reflections at full resolution", "Option, not measured. LARP_FULL_REFLECTIONS=1 (VODKA 0.9.0, larp-more-better): four times the rays.", "LARP_FULL_REFLECTIONS", "1"),
    experiment("exp_pc_rules_off", "This PC's automatic rules off", "Not tested on every processor and card. LARP_PC_RULES=0: what the engine chooses by itself for this processor, card maker and card memory is not chosen. What guards against a lost card stays.", "LARP_PC_RULES", "0"),
    experiment("exp_sharpener_cas", "Experimento: afiador CAS no lugar do NIS", "Sem prova ainda (A/B visual pendente). LARP_SHARPENER=cas: AMD FidelityFX CAS (MIT) no lugar do NIS quando a nitidez for maior que 0. Sem esta linha, o NIS como na 0.6.17.", "LARP_SHARPENER", "cas"),
];

#[cfg(test)]
mod shape_tests {
    use super::{SETTINGS, Shape, size_of};

    #[test]
    fn every_resolution_has_its_shape_and_every_shape_a_resolution() {
        let def = SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
        assert_eq!(def.choices.len(), 24);
        let mut of = [0; 6];
        for c in def.choices {
            let (w, h) = size_of(c.value);
            assert_eq!(c.text, format!("{w}x{h}"));
            let shape = Shape::of(w, h).unwrap_or_else(|| panic!("{}", c.text));
            of[Shape::ALL.iter().position(|&s| s == shape).unwrap()] += 1;
        }
        // 16:9, 16:10, 21:9, 32:9, 3:2, 4:3
        let row = SETTINGS.iter().find(|s| s.key == super::SHAPE_KEY).unwrap();
        assert!(row.choices.iter().map(|c| c.text).eq(Shape::ALL.map(Shape::name)));
        assert_eq!(of, [6, 7, 4, 2, 2, 3]);
        assert_eq!(Shape::of(1366, 768), Some(Shape::Wide16x9));
        assert_eq!(Shape::of(1080, 1920), None);
        assert_eq!(Shape::of(1280, 1024), None);
        assert_eq!(Shape::of(0, 1080), None);
    }
}

#[cfg(test)]
mod mechanics_tests {
    use super::{FovView, Mechanic, SETTINGS, Target, When, is_mechanic};

    #[test]
    fn the_mechanics_tab_has_the_first_person_view_and_every_mechanic_off_by_default() {
        let keys: Vec<&str> = SETTINGS.iter().filter(|s| is_mechanic(s.key)).map(|s| s.key).collect();
        assert_eq!(
            keys,
            [
                "first_person",
                "fov_third_on_foot",
                "fov_third_vehicle",
                "fov_first_on_foot",
                "fov_first_vehicle",
                "vehicle_auto_center",
                "no_letterbox"
            ]
        );
        assert!(!is_mechanic("resolution") && !is_mechanic("no such key"));
        for s in SETTINGS.iter().filter(|s| matches!(s.target, Target::Mechanic(_))) {
            // The default is the game's own, a variable may fix it, and it is none of the title's block.
            assert!(s.target.layer_default().is_some() && s.env.is_some() && !s.target.in_block(), "{}", s.key);
        }
        let views: Vec<_> = SETTINGS
            .iter()
            .filter_map(|s| match s.target {
                Target::Mechanic(Mechanic::Fov(v)) => Some(v),
                _ => None,
            })
            .collect();
        assert_eq!(views, [FovView::ThirdOnFoot, FovView::ThirdVehicle, FovView::FirstOnFoot, FovView::FirstVehicle]);
        let bars = SETTINGS.iter().find(|s| s.key == "no_letterbox").expect("the row");
        assert!(matches!(bars.when, When::Start(_)));
    }
}

#[cfg(test)]
mod hdr_tests {
    use super::{HDR_KEY, HDR_MAX_NITS_KEY, HDR_PAPER_WHITE_KEY, HDR_WHEN, HdrPart, SETTINGS, Target, When};

    #[test]
    fn the_three_hdr_rows_wait_for_the_next_start_and_no_variable_locks_them() {
        let row = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect("the row");
        for (key, part) in [(HDR_KEY, HdrPart::Output), (HDR_MAX_NITS_KEY, HdrPart::MaxNits), (HDR_PAPER_WHITE_KEY, HdrPart::PaperWhite)] {
            let s = row(key);
            assert_eq!(s.target, Target::Hdr(part), "{key}");
            assert_eq!(s.when, When::Start(HDR_WHEN), "{key}");
            // (no variable locks the menu's row: `larp_gpu::hdr` reads them itself, at the start)
            assert_eq!(s.env, None, "{key}");
            assert!(!s.target.in_block(), "{key}");
            // Its default is one of its own choices.
            let default = s.target.layer_default().expect("a default of the layer's");
            assert!(s.choices.iter().any(|c| c.text == default), "{key}: {default}");
        }
        let texts = |key: &str| row(key).choices.iter().map(|c| c.text).collect::<Vec<_>>();
        assert_eq!(texts(HDR_KEY), ["off", "on"]);
        assert_eq!(texts(HDR_MAX_NITS_KEY), ["auto", "400", "600", "800", "1000", "1500", "2000", "4000"]);
        let white = row(HDR_PAPER_WHITE_KEY);
        assert!(white.choices.iter().all(|c| (80.0..=500.0).contains(&c.value)));
        assert!(white.choices.iter().any(|c| c.text == "150" && c.value == 150.0));
    }
}

#[cfg(test)]
mod when_tests {
    use super::{HELD_WITH_RAYS_TOO, REFLECTION_QUALITY_WHEN, RT_LOCAL_SHADOWS_WHEN, SETTINGS, When};

    #[test]
    fn reflection_quality_waits_for_the_next_start() {
        // vodka v0.7.0 (ad61e457, issue #931): changing reflections during play by the
        // title's frame reset was reported to crash; the choice waits for the next start,
        // while the other qualities keep theirs.
        let when = |key: &str| SETTINGS.iter().find(|s| s.key == key).expect("the option is there").when;
        assert_eq!(when("reflection_quality"), When::Start(REFLECTION_QUALITY_WHEN));
        assert_eq!(when("mirror_quality"), When::Reset);
        assert_eq!(when("particle_quality"), When::Now);
    }

    #[test]
    fn ray_traced_local_shadows_wait_for_a_start_only_once_free() {
        // Upstream (larpcity f6ce6b9): a change made in the menu did not
        // reach the picture until a restart (or another row's frame reset),
        // so the menu must not say "at once" for it. FAVELA: while the
        // option is held at "low" with the host's rays too, nothing reaches
        // the picture at any start, and a start waited for is one that
        // changes nothing; once it is free, the upstream's `when`.
        let s = SETTINGS.iter().find(|s| s.key == "rt_local_shadows").expect("the option is there");
        if HELD_WITH_RAYS_TOO.contains(&s.key) {
            assert_eq!(s.when, When::Now);
        } else {
            assert_eq!(s.when, RT_LOCAL_SHADOWS_WHEN);
        }
        assert!(matches!(RT_LOCAL_SHADOWS_WHEN, When::Start(_)));
    }
}

/// FAVELA: DLSS 5's option (`larp_gpu::nr`).
#[cfg(test)]
mod dlss5_tests {
    use super::{DLSS5_KEY, DLSS5_WHEN, Page, SETTINGS, Target, When};

    #[test]
    fn dlss5_is_a_switch_off_by_default_taken_at_the_next_start() {
        let s = SETTINGS.iter().find(|s| s.key == DLSS5_KEY).expect("the option is there");
        assert_eq!(s.target, Target::NeuralRendering);
        assert_eq!(s.env, Some("LARP_DLSS5"));
        assert_eq!(s.when, When::Start(DLSS5_WHEN));
        assert_eq!(s.page, Page::Picture);
        let choices: Vec<(&str, f64)> = s.choices.iter().map(|c| (c.text, c.value)).collect();
        assert_eq!(choices, [("off", 0.0), ("on", 1.0)]);
        assert_eq!(Target::NeuralRendering.layer_default(), Some("off"));
        assert!(!Target::NeuralRendering.in_block(), "one of the layer's own options, no field of the title's");
        // One option only sets it.
        assert_eq!(SETTINGS.iter().filter(|s| s.target == Target::NeuralRendering).count(), 1);
    }
}

/// FAVELA: DLSS Ray Reconstruction's option (`larp_gpu::rr`).
#[cfg(test)]
mod ray_reconstruction_tests {
    use super::{Page, SETTINGS, Target, When};

    #[test]
    fn ray_reconstruction_is_a_switch_off_by_default_taken_while_the_game_runs() {
        let s = SETTINGS.iter().find(|s| s.key == "ray_reconstruction").expect("the option is there");
        assert_eq!(s.target, Target::RayReconstruction);
        assert_eq!(s.env, Some("LARP_DLSS_RR"));
        assert_eq!(s.when, When::Now);
        assert_eq!(s.page, Page::Picture);
        let choices: Vec<(&str, f64)> = s.choices.iter().map(|c| (c.text, c.value)).collect();
        assert_eq!(choices, [("off", 0.0), ("on", 1.0)]);
        assert_eq!(Target::RayReconstruction.layer_default(), Some("off"));
        assert!(!Target::RayReconstruction.in_block(), "one of the layer's own options, no field of the title's");
        // One option only sets it.
        assert_eq!(SETTINGS.iter().filter(|s| s.target == Target::RayReconstruction).count(), 1);
    }
}

#[cfg(test)]
mod xess_tests {
    use super::{FRAME_GENERATION_BACKEND_KEY, FRAME_GENERATOR_KEY, SETTINGS, Target, When, XELL_KEY, xess_follow};

    /// FAVELA (14/12): XeSS is a frame generator of the file (its word, 3),
    /// and the two lines of XeSS Frame Generation follow each other as the
    /// launcher writes them.
    #[test]
    fn xess_is_a_frame_generator_and_its_backend_goes_with_it() {
        let g = SETTINGS.iter().find(|s| s.key == FRAME_GENERATOR_KEY).expect("the generator");
        assert_eq!(g.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(), [("dlss", 1.0), ("fsr", 2.0), ("xess", 3.0)]);
        let b = FRAME_GENERATION_BACKEND_KEY;
        // The generator takes the backend along.
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("xess"), None), Some((b, Some("xess"))));
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("XeSS"), Some("ngx")), Some((b, Some("xess"))));
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("3"), Some("streamline")), Some((b, Some("xess"))));
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("xess"), Some("xess")), None, "already so");
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("dlss"), Some("xess")), Some((b, Some("ngx"))));
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, None, Some("2")), Some((b, Some("ngx"))), "the default after XeSS");
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("fsr"), Some("streamline")), None, "Streamline is not XeSS's: left");
        assert_eq!(xess_follow(FRAME_GENERATOR_KEY, Some("dlss"), None), None);
        // The backend takes the generator along.
        assert_eq!(xess_follow(b, Some("dlss"), Some("xess")), Some((FRAME_GENERATOR_KEY, Some("xess"))));
        assert_eq!(xess_follow(b, None, Some("xefg")), Some((FRAME_GENERATOR_KEY, Some("xess"))));
        assert_eq!(xess_follow(b, Some("xess"), Some("ngx")), Some((FRAME_GENERATOR_KEY, None)));
        assert_eq!(xess_follow(b, Some("xess"), None), Some((FRAME_GENERATOR_KEY, None)));
        assert_eq!(xess_follow(b, Some("fsr"), Some("ngx")), None);
        // Any other key: nothing.
        assert_eq!(xess_follow("reflex", Some("xess"), None), None);
    }

    /// XeLL: a switch on by default, taken while the game runs, the
    /// variable `LARP_XELL` winning over the file.
    #[test]
    fn xell_is_a_switch_on_by_default_taken_at_once() {
        let x = SETTINGS.iter().find(|s| s.key == XELL_KEY).expect("the XeLL row");
        assert_eq!(x.target, Target::Xell);
        assert_eq!(x.target.layer_default(), Some("on"));
        assert!(!x.target.in_block());
        assert_eq!(x.when, When::Now);
        assert_eq!(x.env, Some("LARP_XELL"));
        assert_eq!(x.choices.iter().map(|c| c.text).collect::<Vec<_>>(), ["off", "on"]);
        // Right under Frame Warp, before Anti-Lag 2 (the latency rows together).
        let at = |k: &str| SETTINGS.iter().position(|s| s.key == k).expect("the row");
        assert_eq!(at(XELL_KEY), at("frame_warp") + 1);
        assert!(at(XELL_KEY) < at("anti_lag"));
    }
}

/// FAVELA (19/12): the camera's effects and the frame counter's panel.
#[cfg(test)]
mod camera_and_overlay_tests {
    use super::{SETTINGS, Target, When};

    #[test]
    fn every_camera_effect_is_the_games_own_unless_left_out() {
        let rows: Vec<_> = SETTINGS.iter().filter(|s| matches!(s.target, Target::Camera(_))).collect();
        assert_eq!(rows.iter().map(|s| s.key).collect::<Vec<_>>(), ["vignette", "aim_vignette", "dark_edges", "heat_haze", "depth_of_field"]);
        for s in rows {
            assert_eq!(s.target.layer_default(), Some("on"), "{}", s.key);
            assert!(matches!(s.when, When::Start(_)) && s.env.is_some() && !s.target.in_block(), "{}", s.key);
            assert_eq!(s.choices.iter().map(|c| c.text).collect::<Vec<_>>(), ["off", "on"], "{}", s.key);
        }
    }

    #[test]
    fn the_panels_options_take_hold_at_once_and_their_defaults_are_choices() {
        let rows: Vec<_> = SETTINGS.iter().filter(|s| matches!(s.target, Target::Overlay(_) | Target::VramTrim)).collect();
        assert_eq!(
            rows.iter().map(|s| s.key).collect::<Vec<_>>(),
            ["overlay_position", "overlay_opacity", "overlay_size", "overlay_graph", "vram_trim"]
        );
        for s in rows {
            assert_eq!(s.when, When::Now, "{}", s.key);
            let default = s.target.layer_default().expect("a default");
            assert!(s.choices.iter().any(|c| c.text == default), "{}: {default}", s.key);
        }
    }
}
