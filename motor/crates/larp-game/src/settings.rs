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
    /// a part of the output size (`apps/larp` `fsr_render_size`).
    UpscalerScale,
    /// The driver's low latency mode (`larp_gpu::reflex`): 0 off, 1 on,
    /// 2 on with boost.
    Reflex,
    /// AMD's low latency mode, Anti-Lag 2 (`larp_gpu::antilag`): 0 off, 1
    /// on. With Reflex also on, one of the two runs, by the card
    /// (`larp_gpu::antilag::choose`).
    AntiLag,
    /// The frame rate AMD's driver holds the game under while Anti-Lag 2
    /// is on (`larp_gpu::antilag::set_max_fps`): 0 no limit.
    AntiLagMaxFps,
    /// What answers the title's upscaler (`larp_gpu::dlss`): 0 the
    /// title's own, 1 DLSS, 2 FSR.
    Upscaler,
    /// The upscaled picture's sharpening (`larp_gpu::sharpen`): 0 off
    /// to 1.
    Sharpening,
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
    /// What generates them (`larp_gpu::dlssfg`): 1 DLSS, 2 FSR.
    FrameGenerator,
    /// FAVELA: how DLSS frame generation reaches the driver
    /// (`larp_gpu::slfg::ask_backend`): 0 the layer's own NGX path, 1 NVIDIA
    /// Streamline (which alone gives NVIDIA's own dynamic, 101 of
    /// [`Target::FrameGeneration`]). Taken once, before the device is made.
    FrameGenerationBackend,
    /// FAVELA: DLSS 5, NVIDIA's neural rendering (`larp_gpu::dlss::neural_rendering`):
    /// 0 off, the only value until NVIDIA publishes its plugin.
    NeuralRendering,
    /// The levels below the title's choice every streamed texture is asked
    /// for (`larp_gpu::cardmem` `ask_texture_drop`): 0 to 2.
    TextureDetail,
    /// Display language for the layer's menu, overlay and advisor
    /// (`larp_core::i18n`): index into `LANGUAGE_TAGS`, or `None` for auto.
    Language,
    /// The performance panel in the corner (`larp_gpu::overlay::perf`): 0
    /// none, 1 the small one. The whole one is F9's alone, for the session.
    FpsCounter,
    /// The console the title sees (`larp_gpu::console`): 0 Series X, 1
    /// Series S. `larp run` reads it before the title starts.
    Console,
    /// How the title's rays are traced (`larp_gpu::ask_host_ray_tracing`): 0 off, 1 on the
    /// host's ray-tracing cores (written `on`, as the switch before), 2 emulated. `larp run`
    /// reads it before the title starts.
    HostRt,
    /// A size, two u32 fields of the title's settings block: the width at
    /// `width_at`, the height at `height_at`. Its choices' values are
    /// [`size`]'s.
    OutputSize { width_at: usize, height_at: usize },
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
            Target::Sharpening => Some("off"),
            Target::Exposure => Some("0.0 EV"),
            Target::Ambient => Some("1.3"),
            Target::DisplayMode => Some("the launcher's, else fullscreen"),
            Target::Reflex => Some("on"),
            Target::AntiLag => Some("off"),
            Target::AntiLagMaxFps => Some("off"),
            Target::FrameGeneration => Some("off"),
            Target::FrameGenerationTarget => Some("monitor"),
            Target::FrameGenerator => Some("DLSS where the card has it, else FSR"),
            Target::FrameGenerationBackend => Some("ngx"),
            Target::NeuralRendering => Some("off"),
            Target::TextureDetail => Some("full"),
            Target::Language => Some("English"),
            Target::FpsCounter => Some("small"),
            Target::Console => Some("series-x"),
            Target::HostRt => Some("off"),
        }
    }

    /// Whether it sets fields of the title's settings block (else it is one
    /// of the layer's own options).
    pub const fn in_block(self) -> bool {
        match self {
            Target::Field { .. } | Target::OutputSize { .. } => true,
            Target::UpscalerScale
            | Target::Reflex
            | Target::AntiLag
            | Target::AntiLagMaxFps
            | Target::Upscaler
            | Target::Sharpening
            | Target::Exposure
            | Target::Ambient
            | Target::DisplayMode
            | Target::FrameGeneration
            | Target::FrameGenerationTarget
            | Target::FrameGenerator
            | Target::FrameGenerationBackend
            | Target::NeuralRendering
            | Target::TextureDetail
            | Target::FpsCounter
            | Target::Console
            | Target::HostRt
            | Target::Language => false,
        }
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

const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
/// The title's quality levels (its enum table 0x146D70D18 also has
/// Custom 4 and Special 5, which are not offered).
const QUALITY: &[Choice] = &[c("low", 0.0), c("medium", 1.0), c("high", 2.0), c("ultra", 3.0)];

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

/// The key of the console's option, which `larp run` reads before the rest.
pub const CONSOLE_KEY: &str = "console";

/// The key of the option of the host's ray tracing, read as early.
pub const HOST_RT_KEY: &str = "host_rt";

/// The keys of AMD's Anti-Lag 2 and of its frame limit (the launcher
/// writes them: `anti_lag = on`, `anti_lag_max_fps = 60`).
pub const ANTI_LAG_KEY: &str = "anti_lag";
pub const ANTI_LAG_MAX_FPS_KEY: &str = "anti_lag_max_fps";

/// FAVELA: the key of the display mode (`larp_gpu::display_mode`), and the key of the switch it
/// replaced (`borderless = on|off`), read as `display_mode` where the file has no line of that
/// (on borderless, off windowed).
pub const DISPLAY_MODE_KEY: &str = "display_mode";
pub const LEGACY_BORDERLESS_KEY: &str = "borderless";

/// FAVELA: the key of dynamic frame generation's target.
pub const FRAME_GENERATION_TARGET_KEY: &str = "frame_generation_target";

/// FAVELA: the key of the frame generation backend (`ngx` or `streamline`),
/// and why it waits for the next start.
pub const FRAME_GENERATION_BACKEND_KEY: &str = "frame_generation_backend";
pub const FRAME_GENERATION_BACKEND_WHEN: &str = "Streamline is loaded before the device is made, once, at start";

/// When `rt_local_shadows` reaches the picture once its programs translate (larpcity
/// f6ce6b9): not at once, though the title takes the value while it runs. Its row keeps
/// [`When::Now`] while it is in [`HELD_WITH_RAYS_TOO`] (held at "low" at every start, so a
/// change waits for no start); this is its `when` from then on, and the reason wants a key of
/// its own in `file::localize_start_reason` (larp-hle) and the locales then.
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
];

/// Those of [`HELD_WITHOUT_RAYS`] held at the same value with the host's rays too, because
/// programs the title traces with above it do not translate, with ray queries or without: a
/// dispatch of one is dropped and what it was to write stays as it was. Local lights' shadow
/// mask: `shadowmask` `CS_TraceShadowRays_Full`, `_FullAdaptive`, `_Half`, `_Quarter` and
/// `_Eighth` (#07c93bfb77fecebb, #dbdbf36298727135, #002e93a6cc2aa355, #0e64f14fae060d04,
/// #96ccb14ef981fd85), which read a light's structure from the view heap as data ("a
/// descriptor read only as data"). To be emptied when they translate.
pub const HELD_WITH_RAYS_TOO: &[&str] = &["rt_local_shadows"];

/// Every option, in the order of the file and the menu. Left out of the
/// title's graphics, advanced graphics and video parts: what the layer's
/// presentation decides on this host (adapter and output, the other
/// resolutions, refresh rate, the window, triple buffering) and the HDR
/// fields (the layer's swap chain is not an HDR one).
pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "language",
        page: Page::Picture,
        label: "Language",
        about: "Display language for the menu, performance overlay and advisor. Takes effect immediately.",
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
        about: "The small counter in the corner (the rate and the frame time): on or off. F9 shows the whole panel (memory and graph) for this session only; it never opens by itself at start.",
        target: Target::FpsCounter,
        // (the whole panel is F9's alone, for the session: no choice keeps
        // it; an old `full` in the file is read as `small`, `parse`)
        choices: &[c("off", 0.0), c("small", 1.0)],
        when: When::Now,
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
        // buffers again for a changed size.
        target: Target::OutputSize { width_at: 0x654, height_at: 0x658 },
        choices: &[
            c("3840x2160", size(3840, 2160)),
            c("5120x1440", size(5120, 1440)),
            c("3840x1600", size(3840, 1600)),
            c("3440x1440", size(3440, 1440)),
            c("2560x1440", size(2560, 1440)),
            c("2560x1080", size(2560, 1080)),
            c("1920x1080", size(1920, 1080)),
            c("1664x936", size(1664, 936)),
            c("1280x720", size(1280, 720)),
        ],
        when: When::Start("the title makes its window and back buffers at this size once, at start"),
        env: Some("LARP_RESOLUTION"),
    },
    Setting {
        key: "frame_rate",
        page: Page::Picture,
        label: "Frame-rate cap",
        about: "Frames a second the title aims for: the frame interval it asks for and the least step of its game clock.",
        // video.frameRateLimit: frame_settings_apply_display_q makes the
        // target interval and the game timer's least step from it at
        // every apply.
        target: field(0x660, Kind::U32),
        choices: &[c("30", 30.0), c("40", 40.0), c("60", 60.0)],
        when: When::Now,
        env: Some("LARP_FRAME_RATE"),
    },
    Setting {
        key: "upscaler",
        page: Page::Picture,
        label: "Upscaler",
        about: "What upscales the picture: NVIDIA DLSS, or AMD FSR (FSR 4 on the AMD cards that have it, else FSR 3.1), in place of the title's own, which renders at two thirds of the output size (off).",
        target: Target::Upscaler,
        choices: &[c("off", 0.0), c("dlss", 1.0), c("fsr", 2.0)],
        when: When::Reset,
        env: Some("LARP_UPSCALER"),
    },
    Setting {
        key: "upscaler_mode",
        page: Page::Picture,
        label: "Upscaler mode",
        about: "Render size while DLSS or FSR upscales, each side as a part of the output's: quality 0.667, balanced 0.58, performance 0.5, ultra performance 0.333, to the nearest multiple of 16 pixels.",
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
        key: "frame_generator",
        page: Page::Picture,
        label: "Frame generator",
        about: "What generates the pictures between the title's frames: NVIDIA DLSS frame generation, or AMD FSR's. Either works with either upscaler.",
        target: Target::FrameGenerator,
        choices: &[c("dlss", 1.0), c("fsr", 2.0)],
        when: When::Now,
        env: Some("LARP_FRAME_GENERATOR"),
    },
    Setting {
        key: FRAME_GENERATION_BACKEND_KEY,
        page: Page::Picture,
        label: "Frame generation backend",
        about: "How DLSS frame generation runs: the layer's own (ngx), or through NVIDIA Streamline, which alone gives NVIDIA's own Dynamic Multi Frame Generation (frame generation: dynamic_nvidia). Streamline paces the frames itself; FSR frame generation does not run with it.",
        target: Target::FrameGenerationBackend,
        choices: &[c("ngx", 0.0), c("streamline", 1.0)],
        when: When::Start(FRAME_GENERATION_BACKEND_WHEN),
        env: Some("LARP_FG_BACKEND"),
    },
    Setting {
        key: "dlss5",
        page: Page::Picture,
        label: "DLSS 5",
        about: "NVIDIA's neural rendering: a model that adds light and material detail to the finished frame, beside upscaling and frame generation. It runs once NVIDIA publishes its plugin for developers (sl.dlss_nr.dll).",
        target: Target::NeuralRendering,
        choices: &[c("off", 0.0)],
        when: When::Now,
        env: None,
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
        about: "The title's temporal anti-aliasing: 0 turns it off, above 0 on (1 is the title's default; automatically 0 when DLSS, FSR, or DittoSR is active unless overridden here or by LARP_KEEP_GAME_TAA=1).",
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
    untested("reflection_quality", "Reflection quality", "Quality of reflections.", 0x4c4, Kind::I32, QUALITY, When::Reset),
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
];

#[cfg(test)]
mod when_tests {
    use super::{HELD_WITH_RAYS_TOO, RT_LOCAL_SHADOWS_WHEN, SETTINGS, When};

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
