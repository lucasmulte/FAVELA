//! DLSS 5's neural rendering (NGX feature 18, the model
//! `nvngx_dlssnr.dll`): who asks for it, whether it may run, and how it
//! stands, for the log and the F10 menu. What runs is stage 3, the
//! evaluation on the finished frame (`crate::nr_final`); the calls to NGX
//! are [`crate::dlss`]'s.
//!
//! The asker of every build is the `dlss5` setting, taken at the start
//! ([`ask`]), and it is held by [`PICTURE_PROVEN`]: until the picture is
//! proven, `on` is answered with why not and nothing of it runs. Not asked,
//! or held, no folder, file, texture, shader or NGX call of it is touched.
//!
//! The proof's own asker, only in a build with the cargo feature
//! `dlss5-experimento`, is `LARP_DLSS5=<stage>`, which wins and is not held:
//! - `1`: a feature is made once, on a list of the upscaler's, and released
//!   again, and nothing of the picture;
//! - `2`: evaluated in place on the upscaler's output, ahead of the title's
//!   tone mapping: the red picture of 2026-12-15, kept to compare with;
//! - `3`: what the setting turns on, its picture not proven yet.
//!
//! A refusal (no file, a file that is not NVIDIA's, NGX's own) ends it for
//! the run: the frame goes out as it would have without it. Nothing is
//! worked around.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};

/// Whether the picture has been proven -- the hold on the setting's word.
/// It turns `true` only in the commit that brings the proof asked by
/// `docs/dlss5-design.md` ("The gate of the picture"). `tools/dlss5-pacote.py`
/// reads this very line for the package's `dlss5_imagem=1`.
pub const PICTURE_PROVEN: bool = false;

/// Whether it is offered before that, off and called experimental in every
/// text (the owner's word of 2026-12-22, for when NVIDIA takes it in the
/// game). It turns `true` only in the commit that brings that run's
/// `DLSS 5 state: running`. `tools/dlss5-pacote.py` reads this very line for
/// the package's `dlss5_experimental=1`.
pub const OFFERED_AS_EXPERIMENT: bool = true;

/// Whether the setting's `on` is taken.
const OFFERED: bool = PICTURE_PROVEN || OFFERED_AS_EXPERIMENT;

/// The setting's word, as the settings file's apply gives it ([`ask`]): 0
/// not asked, 1 off, 2 on.
static ASKED: AtomicU8 = AtomicU8::new(0);

/// The `dlss5` setting's apply: what the file asks for (or `None`, nothing
/// asked). What it is when [`stage`] is first asked stands for the run.
pub fn ask(on: Option<bool>) {
    ASKED.store(on.map_or(0, |on| 1 + u8::from(on)), Relaxed);
}

fn setting_asks() -> bool {
    ASKED.load(Relaxed) == 2
}

/// A variable of the experiment's: read only in its own build.
pub(crate) fn variable(name: &str) -> Option<String> {
    if cfg!(feature = "dlss5-experimento") { std::env::var(name).ok().filter(|v| !v.trim().is_empty()) } else { None }
}

/// The stage a value of `LARP_DLSS5` names (the experiment's build alone).
fn stage_of(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        Some("3") => 3,
        _ => 0,
    }
}

/// The card, as far as DLSS 5 goes (NVIDIA gives it for GeForce RTX 50).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Card {
    NotNvidia,
    Older,
    Rtx50,
}

fn card() -> Card {
    static CARD: OnceLock<Card> = OnceLock::new();
    *CARD.get_or_init(|| match (crate::extras::card_is_nvidia(), crate::extras::card_generation()) {
        (false, _) => Card::NotNvidia,
        (true, crate::extras::Generation::Rtx50OrNewer) => Card::Rtx50,
        (true, _) => Card::Older,
    })
}

/// The stage the setting's word asks for, under its holds: the finished
/// frame's (3) or nothing, never the upscaler's output's (2). `card` is
/// asked only where the rest lets it run.
fn stage_of_setting(asked: bool, offered: bool, card: impl FnOnce() -> Card) -> u8 {
    if asked && offered && card() == Card::Rtx50 { 3 } else { 0 }
}

/// The stage of this run, read once, after the settings file was.
pub(crate) fn stage() -> u8 {
    static STAGE: OnceLock<u8> = OnceLock::new();
    *STAGE.get_or_init(|| {
        let stage = stage_of(variable("LARP_DLSS5").as_deref());
        if stage > 0 {
            tracing::info!(target: "larp_gpu::host", "DLSS 5: stage {stage} asked by LARP_DLSS5 (an experiment's build; its picture is not proven)");
            return stage;
        }
        let stage = stage_of_setting(setting_asks(), OFFERED, card);
        if setting_asks() && stage == 0 {
            state_line(if OFFERED { "card" } else { "picture-not-proven" }, None);
        }
        stage
    })
}

/// Whether the finished frame's evaluation (stage 3) was asked for and may
/// run: false in every run that did not ask, and then nothing else of DLSS 5
/// is looked at.
#[inline]
pub fn on_final_frame() -> bool {
    stage() == 3
}

/// Whether the upscaler's path has something to do (stages 1 and 2).
#[cfg(feature = "dlss5-experimento")]
pub(crate) fn on_upscaler() -> bool {
    matches!(stage(), 1 | 2) && !stopped()
}

// ---- how the run stands ---------------------------------------------------

/// Why it ended for this run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The model's file is nowhere it is looked for.
    NoModel,
    /// A file is there and is not taken: why.
    NotTaken(String),
    /// NGX refused to make the feature: its code.
    Refused(u32),
    /// An evaluation failed: NGX's code.
    Failed(u32),
    /// Something of ours: the picture's format, a texture not made.
    Unfit(String),
}

static END: OnceLock<End> = OnceLock::new();
/// The version of the model's file taken.
static MODEL: OnceLock<String> = OnceLock::new();
static RAN: AtomicBool = AtomicBool::new(false);
/// The pass's last median on this card, in microseconds (0: not yet).
static COST_US: AtomicU32 = AtomicU32::new(0);
/// The interface would go through the model: the pass is held back.
static INTERFACE_INSIDE: AtomicBool = AtomicBool::new(false);

/// The line the launcher may read: its words do not change. Under the
/// product filter's own target.
fn state_line(state: &str, code: Option<u32>) {
    tracing::info!(
        target: "larp_gpu::host",
        "DLSS 5 state: {state} code={} model={}",
        code.map_or_else(|| "none".to_owned(), |c| format!("{c:#010x}")),
        MODEL.get().map_or("none", String::as_str)
    );
}

/// Whether it has ended for this run.
#[inline]
pub(crate) fn stopped() -> bool {
    END.get().is_some()
}

/// Ends it for this run, once, with the reason in the log.
pub(crate) fn end(why: End) {
    let (word, code, text) = match &why {
        End::NoModel => ("no-model", None, format!("{} is nowhere it is looked for", crate::nr_final::MODEL)),
        End::NotTaken(why) => ("model-not-taken", None, format!("the model's file is not taken: {why}")),
        End::Refused(code) => ("refused", Some(*code), format!("NGX refused the neural rendering feature ({code:#x}: {})", meaning(*code))),
        End::Failed(code) => ("failed", Some(*code), format!("an evaluation failed ({code:#x}: {})", meaning(*code))),
        End::Unfit(why) => ("unfit", None, why.clone()),
    };
    if END.set(why).is_ok() {
        tracing::warn!(target: "larp_gpu::host", "DLSS 5: off for this run, the picture is as it was: {text}");
        state_line(word, code);
    }
}

/// The driver is older than the model asks (`NVSDK_NGX_Result_FAIL_OutOfDate`).
const OUT_OF_DATE: u32 = 0xBAD0_000C;

/// The words of an NGX result (`nvsdk_ngx_defs.h`, `NVSDK_NGX_Result`).
fn meaning(code: u32) -> &'static str {
    match code {
        0xBAD0_0001 => "not supported here",
        0xBAD0_000B => "not initialised, most often its library was not found",
        OUT_OF_DATE => "out of date",
        0xBAD0_000D => "not enough of the card's memory",
        0xBAD0_0011 => "denied",
        _ => "NGX's own code",
    }
}

pub(crate) fn model_taken(version: &str) {
    let _ = MODEL.set(version.to_owned());
}

/// A feature for an output of `output` was made (said once).
pub(crate) fn feature_made(output: [u32; 2]) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            target: "larp_gpu::host",
            output = format_args!("{}x{}", output[0], output[1]),
            "DLSS 5: neural rendering feature made (NGX feature 18)"
        );
    }
}

/// A finished frame was evaluated. Said at the first, and again after it was
/// held back: the launcher takes the log's last word.
pub(crate) fn ran() {
    if runs_anew(&RAN, &INTERFACE_INSIDE) {
        state_line("running", None);
    }
}

fn runs_anew(ran: &AtomicBool, held_back: &AtomicBool) -> bool {
    let first = !ran.swap(true, Relaxed);
    // (Read first: this is asked at every frame.)
    let back = held_back.load(Relaxed) && held_back.swap(false, Relaxed);
    first || back
}

/// The pass is held back, the interface being drawn into the picture.
pub(crate) fn interface_inside() {
    if !INTERFACE_INSIDE.swap(true, Relaxed) {
        state_line("interface-in-the-picture", None);
    }
}

pub(crate) fn cost(ms: f64) {
    COST_US.store((ms * 1000.0) as u32, Relaxed);
}

/// What the menu's line is made of.
struct Stand<'a> {
    card: Card,
    offered: bool,
    /// Offered with its picture not proven.
    experiment: bool,
    model: bool,
    dlss: bool,
    /// The setting now, and whether this run started with it.
    asked: bool,
    started: bool,
    end: Option<&'a End>,
    inside: bool,
    ran: bool,
    cost_us: u32,
}

/// The menu's line: its text's key and what goes in it. What this run did
/// comes first, then the first thing missing (the launcher's order,
/// `docs/dlss5-design.md`).
fn line(s: &Stand) -> (&'static str, Option<String>) {
    match s.end {
        Some(End::NoModel) => return ("status.dlss5_no_model", None),
        Some(End::NotTaken(why)) => return ("status.dlss5_not_taken", Some(why.clone())),
        Some(End::Refused(OUT_OF_DATE)) => return ("status.dlss5_driver", None),
        Some(End::Refused(code) | End::Failed(code)) => return ("status.dlss5_refused", Some(format!("{code:#x}"))),
        Some(End::Unfit(why)) => return ("status.dlss5_unfit", Some(why.clone())),
        None => {}
    }
    if s.started && !s.asked {
        return ("status.dlss5_off_next", None);
    }
    if s.started && s.inside {
        return ("status.dlss5_interface", None);
    }
    if s.started && s.ran {
        return match s.cost_us {
            0 => ("status.dlss5_running", None),
            us => ("status.dlss5_cost", Some(format!("{:.1}", f64::from(us) / 1000.0))),
        };
    }
    if !s.started {
        match s.card {
            Card::NotNvidia => return ("status.dlss5_only_nvidia", None),
            Card::Older => return ("status.dlss5_rtx50", None),
            Card::Rtx50 if !s.offered => return ("status.dlss5_not_proven", None),
            Card::Rtx50 if !s.model => return ("status.dlss5_no_model", None),
            Card::Rtx50 => {}
        }
    }
    if !s.dlss {
        return ("status.dlss5_needs_dlss", None);
    }
    match (s.started, s.asked) {
        (true, _) => ("status.dlss5_waiting", None),
        (false, true) => ("status.dlss5_next_start", None),
        (false, false) if s.experiment => ("status.dlss5_experimental", None),
        (false, false) => ("status.dlss5_off", None),
    }
}

/// For the settings menu: how DLSS 5 stands, or the one thing it lacks.
/// Only looks: no file is checked for it, and NGX is not asked.
pub fn status() -> String {
    let (key, with) = line(&Stand {
        card: card(),
        offered: OFFERED,
        experiment: !PICTURE_PROVEN,
        model: crate::nr_final::model_there(),
        dlss: crate::dlss::dlss_asked_for(),
        asked: setting_asks() || variable("LARP_DLSS5").is_some(),
        started: on_final_frame(),
        end: END.get(),
        inside: INTERFACE_INSIDE.load(Relaxed),
        ran: RAN.load(Relaxed),
        cost_us: COST_US.load(Relaxed),
    });
    match with {
        Some(with) => larp_core::i18n::format(key, &[&with]),
        None => larp_core::i18n::text(key).to_owned(),
    }
}

// ---- how strong ------------------------------------------------------------

/// The evaluation's parameters. [`Knobs::PRODUCT`] is what the setting runs
/// with; the experiment's build takes each from a variable of its own, and
/// `LARP_DLSS5_TUNE` gives the four strengths at once where theirs is unset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Knobs {
    /// `LARP_DLSS5_INTENSIDADE`
    pub intensity: f32,
    /// `LARP_DLSS5_TOM`: light, dark and colour.
    pub tone: f32,
    /// `LARP_DLSS5_ESTRUTURA`
    pub structure: f32,
    /// `LARP_DLSS5_PELE`
    pub skin: f32,
    /// `LARP_DLSS5_PRESET`
    pub preset: u32,
    /// `LARP_DLSS5_ESTILO`
    pub style: u32,
    /// `LARP_DLSS5_AUTO_MASK`
    pub auto_mask: bool,
    /// `LARP_DLSS5_MASCARA_MODO`
    pub mask_blend: u32,
}

impl Knobs {
    /// The strengths NVIDIA's own RTX Remix runs it with by default (its
    /// public code, MIT; `rtx_dlss_neural_rendering.h`): with all at 1.0 our
    /// pictures of 2026-12-20 came back with the shadows lifted and the
    /// highlights pressed down. A candidate, not a proof.
    const PRODUCT: Knobs =
        Knobs { intensity: 1.0, tone: 0.3, structure: 0.7, skin: 0.5, preset: 0, style: 0, auto_mask: false, mask_blend: 0 };

    fn of(var: impl Fn(&str) -> Option<String>) -> Knobs {
        let strength = |name: &str| var(name).and_then(|v| v.trim().parse::<f32>().ok()).filter(|t| (0.0..=4.0).contains(t));
        let word = |name: &str, or: u32| var(name).and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| *n <= 15).unwrap_or(or);
        let all = strength("LARP_DLSS5_TUNE");
        let one = |name: &str, or: f32| strength(name).or(all).unwrap_or(or);
        let p = Knobs::PRODUCT;
        Knobs {
            intensity: one("LARP_DLSS5_INTENSIDADE", p.intensity),
            tone: one("LARP_DLSS5_TOM", p.tone),
            structure: one("LARP_DLSS5_ESTRUTURA", p.structure),
            skin: one("LARP_DLSS5_PELE", p.skin),
            preset: word("LARP_DLSS5_PRESET", p.preset),
            style: word("LARP_DLSS5_ESTILO", p.style),
            auto_mask: matches!(var("LARP_DLSS5_AUTO_MASK").as_deref().map(str::trim), Some("1" | "on" | "true")),
            mask_blend: word("LARP_DLSS5_MASCARA_MODO", p.mask_blend),
        }
    }
}

pub(crate) fn knobs() -> &'static Knobs {
    static KNOBS: OnceLock<Knobs> = OnceLock::new();
    KNOBS.get_or_init(|| {
        let knobs = Knobs::of(variable);
        tracing::info!(target: "larp_gpu::host", "DLSS 5: evaluated with {knobs:?}");
        knobs
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_asks_for_the_finished_frame_alone_and_only_once_proven() {
        assert_eq!(stage_of_setting(false, true, || panic!("the card is not asked")), 0);
        assert_eq!(stage_of_setting(true, false, || panic!("the card is not asked")), 0, "not proven, not on");
        assert_eq!(stage_of_setting(true, true, || Card::Rtx50), 3, "never the upscaler's output (2)");
        assert_eq!(stage_of_setting(true, true, || Card::Older), 0);
        assert_eq!(stage_of_setting(true, true, || Card::NotNvidia), 0);
    }

    /// A run that does not ask (this one): nothing of it is looked at.
    #[test]
    fn a_run_that_does_not_ask_touches_nothing() {
        assert_eq!(stage(), 0);
        assert!(!on_final_frame() && !crate::nr_final::wanted());
        assert!(crate::nr_final::folder().is_none(), "no folder is given to NGX or Streamline");
        assert!(!crate::nr_final::took_list());
        assert!(END.get().is_none() && MODEL.get().is_none() && !RAN.load(Relaxed));
    }

    /// Without the cargo feature no variable opens it, the hold included.
    #[test]
    fn a_product_build_reads_no_variable_of_the_experiment() {
        if cfg!(feature = "dlss5-experimento") {
            assert!(variable("PATH").is_some());
        } else {
            assert_eq!(variable("PATH"), None);
            assert_eq!(*knobs(), Knobs::PRODUCT);
        }
    }

    #[test]
    fn running_is_said_again_after_it_was_held_back() {
        let (ran, held_back) = (AtomicBool::new(false), AtomicBool::new(false));
        assert!(runs_anew(&ran, &held_back));
        assert!(!runs_anew(&ran, &held_back), "said once");
        held_back.store(true, Relaxed);
        assert!(runs_anew(&ran, &held_back), "or the log's last word would be that it did not run");
        assert!(!runs_anew(&ran, &held_back));
    }

    #[test]
    fn stages_are_named_by_their_number_alone() {
        for (value, stage) in [(None, 0), (Some("0"), 0), (Some("on"), 0), (Some("1"), 1), (Some(" 2 "), 2), (Some("3"), 3), (Some("4"), 0)] {
            assert_eq!(stage_of(value), stage, "{value:?}");
        }
    }

    #[test]
    fn each_strength_has_its_own_key_and_tune_fills_the_rest() {
        assert_eq!(Knobs::of(|_| None), Knobs::PRODUCT);
        let k = Knobs::of(|n| match n {
            "LARP_DLSS5_TUNE" => Some("1".into()),
            "LARP_DLSS5_TOM" => Some("0".into()),
            "LARP_DLSS5_PRESET" => Some("2".into()),
            _ => None,
        });
        assert_eq!((k.intensity, k.tone, k.structure, k.skin, k.preset), (1.0, 0.0, 1.0, 1.0, 2));
        for bad in ["9", "-1", "nan", "muito", "inf"] {
            assert_eq!(Knobs::of(|_| Some(bad.into())).tone, Knobs::PRODUCT.tone, "{bad}");
        }
        assert!(Knobs::of(|n| (n == "LARP_DLSS5_AUTO_MASK").then(|| "1".into())).auto_mask);
    }

    #[test]
    fn the_menu_says_the_first_thing_missing() {
        let all = || Stand {
            card: Card::Rtx50,
            offered: true,
            experiment: false,
            model: true,
            dlss: true,
            asked: true,
            started: true,
            end: None,
            inside: false,
            ran: true,
            cost_us: 9210,
        };
        let key = |s: Stand| line(&s).0;
        assert_eq!(line(&all()), ("status.dlss5_cost", Some("9.2".into())));
        assert_eq!(key(Stand { cost_us: 0, ..all() }), "status.dlss5_running");
        assert_eq!(key(Stand { ran: false, ..all() }), "status.dlss5_waiting", "on is not running yet");
        assert_eq!(key(Stand { ran: false, dlss: false, ..all() }), "status.dlss5_needs_dlss");
        assert_eq!(key(Stand { inside: true, ..all() }), "status.dlss5_interface");
        assert_eq!(key(Stand { asked: false, ..all() }), "status.dlss5_off_next");
        let idle = || Stand { started: false, ran: false, cost_us: 0, ..all() };
        assert_eq!(key(idle()), "status.dlss5_next_start");
        assert_eq!(key(Stand { asked: false, ..idle() }), "status.dlss5_off");
        assert_eq!(key(Stand { asked: false, experiment: true, ..idle() }), "status.dlss5_experimental");
        assert_eq!(key(Stand { asked: false, experiment: true, model: false, ..idle() }), "status.dlss5_no_model");
        assert_eq!(key(Stand { dlss: false, ..idle() }), "status.dlss5_needs_dlss");
        assert_eq!(key(Stand { model: false, dlss: false, ..idle() }), "status.dlss5_no_model");
        assert_eq!(key(Stand { offered: false, experiment: true, model: false, asked: false, ..idle() }), "status.dlss5_not_proven");
        assert_eq!(key(Stand { card: Card::Older, offered: false, ..idle() }), "status.dlss5_rtx50");
        assert_eq!(key(Stand { card: Card::NotNvidia, offered: false, ..idle() }), "status.dlss5_only_nvidia");
        let ended = |end: End| line(&Stand { end: Some(&end), ran: false, ..all() });
        assert_eq!(ended(End::Refused(0xBAD0_000B)), ("status.dlss5_refused", Some("0xbad0000b".into())));
        assert_eq!(ended(End::Refused(OUT_OF_DATE)).0, "status.dlss5_driver");
        assert_eq!(ended(End::NoModel).0, "status.dlss5_no_model");
        for key in [
            "cost", "running", "waiting", "interface", "off_next", "next_start", "off", "experimental", "needs_dlss", "no_model", "not_proven", "rtx50",
            "only_nvidia", "refused", "driver", "not_taken", "unfit",
        ] {
            assert!(larp_core::i18n::lookup(&format!("status.dlss5_{key}")).is_some(), "{key}");
        }
    }
}
