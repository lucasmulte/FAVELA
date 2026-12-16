//! DLSS 5's neural rendering (NGX feature 18, the model
//! `nvngx_dlssnr.dll`): asking NGX's core for it on the upscaler's own
//! path ([`crate::dlss`]). Two askers: the experiment's variable
//! `LARP_DLSS5` (which wins, and names its stage), and the `dlss5`
//! setting's word, taken at the start through [`ask`]. The setting's
//! word is gated by [`PICTURE_PROVEN`]: until the evaluated picture is
//! proven faithful, asking by the setting alone keeps it off, said
//! once in the log -- a switch that can be picked is not a picture
//! that has been earned. Nothing runs in a run neither asker names.
//!
//! The plugin's options structure, which no SDK header carries, was
//! recovered from the plugin itself on 2026-12-15 (`docs/dlss5-design.md`:
//! its type id, its versions and the fields its own `slSetData` reads).
//! This module is the experiment's bookkeeping only: the stage asked for,
//! and the run's state, so that a refusal is final for the run and no
//! frame pays for a second try. The calls are [`crate::dlss`]'s.
//!
//! The stages, one at a time by design:
//! - `LARP_DLSS5=1`: a feature is made once, on a list of the
//!   upscaler's, and released again — whether the core maps feature 18
//!   to the model at all, and nothing of the picture.
//! - `LARP_DLSS5=2`: a feature is made and evaluated on the finished
//!   frame, in place, after Super Resolution (or Ray Reconstruction)
//!   has written it.
//!
//! A creation the core refuses, and an evaluation that fails, each end
//! the experiment for the run: the frame goes out as it would have
//! without it, and the line that says so is in the log.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};

/// The stage a value of `LARP_DLSS5` asks for: 0 nothing, 1 the making
/// of a feature alone, 2 the making and its evaluation.
fn stage_of(value: Option<&str>) -> u8 {
    match value {
        Some("1") => 1,
        Some("2") | Some("on") | Some("true") => 2,
        _ => 0,
    }
}

/// The setting's word, as the settings file's apply gives it
/// ([`ask`]): 0 not asked, 1 off, 2 on.
static ASKED: AtomicU8 = AtomicU8::new(0);

/// The `dlss5` setting's apply: what the file asks for (or `None`,
/// nothing asked). Taken at the start, like the setting says.
pub fn ask(on: Option<bool>) {
    ASKED.store(match on {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }, Relaxed);
}

/// What the setting asks for, once the apply has run.
fn setting_asks() -> Option<bool> {
    match ASKED.load(Relaxed) {
        1 => Some(false),
        2 => Some(true),
        _ => None,
    }
}

/// Whether the evaluated picture has been proven faithful -- the
/// gate on the setting's word. The proof of 2026-12-15 made and
/// evaluated the feature in game, but the picture came out hot and
/// blown: the model reads the display-referred colour after tone
/// mapping and this path hands it the upscaler's linear HDR output
/// (the title's own context is made `hdr`, its tone mapping still to
/// come). Until a run proves the picture with the colour in the
/// state the model reads, this stays `false` and the setting's `on`
/// is a word the run answers with why not, never with the picture.
/// The experiment's variable is not gated: it is how the proof is
/// made.
const PICTURE_PROVEN: bool = false;

/// The stage the setting's word asks for, under the gate: the full
/// evaluation once the picture is proven, nothing before it.
fn stage_of_setting(asked: Option<bool>, proven: bool) -> u8 {
    match (asked, proven) {
        (Some(true), true) => 2,
        _ => 0,
    }
}

/// The stage this run asks for, read once: the variable's stage
/// where it names one, else the setting's word under its gate.
pub(crate) fn stage() -> u8 {
    static STAGE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *STAGE.get_or_init(|| {
        let value = std::env::var("LARP_DLSS5").ok();
        let stage = stage_of(value.as_deref());
        if value.is_some() && stage == 0 {
            tracing::warn!(
                value = value.as_deref().unwrap_or(""),
                "DLSS 5: LARP_DLSS5 names no stage (1 makes a feature, 2 evaluates it); the experiment is off"
            );
        }
        if stage > 0 {
            stage
        } else {
            let asked = setting_asks();
            if asked == Some(true) && !PICTURE_PROVEN {
                tracing::warn!(
                    "DLSS 5: the setting asks for it, but its picture is not proven yet \
                     (the model reads the finished frame's colour after tone mapping; \
                     this path hands it the upscaler's HDR output); it stays off"
                );
            }
            stage_of_setting(asked, PICTURE_PROVEN)
        }
    })
}

/// Whether the experiment runs at all in this run.
pub(crate) fn wanted() -> bool {
    stage() > 0
}

/// Whether frames are to be evaluated (stage 2), not only a feature made.
pub(crate) fn evaluates() -> bool {
    stage() >= 2
}

/// The evaluation's tuning as the experiment's knobs name it, read
/// once: an automatic mask in place of the control mask this path
/// hands the model none of (`LARP_DLSS5_AUTO_MASK=1` -- the plugin
/// reads a mask from the title, this path has none to give), and a
/// scale on the tuning values (`LARP_DLSS5_TUNE`, 1.0 the neutral the
/// recovered options themselves carry). A run that names neither
/// evaluates exactly as the proof did.
pub(crate) struct Knobs {
    pub auto_mask: bool,
    pub tune: f32,
}

/// Whether a value of `LARP_DLSS5_AUTO_MASK` asks for the mask.
fn mask_of(value: Option<&str>) -> bool {
    matches!(value, Some("1") | Some("on") | Some("true"))
}

/// The scale a value of `LARP_DLSS5_TUNE` asks for: the value itself
/// inside 0..=4, the neutral 1.0 for anything else.
fn tune_of(value: Option<&str>) -> f32 {
    value
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|t| t.is_finite() && (0.0..=4.0).contains(t))
        .unwrap_or(1.0)
}

pub(crate) fn knobs() -> &'static Knobs {
    static KNOBS: std::sync::OnceLock<Knobs> = std::sync::OnceLock::new();
    KNOBS.get_or_init(|| {
        let auto_mask = mask_of(std::env::var("LARP_DLSS5_AUTO_MASK").ok().as_deref());
        let tune = tune_of(std::env::var("LARP_DLSS5_TUNE").ok().as_deref());
        if auto_mask || tune != 1.0 {
            tracing::info!(
                auto_mask,
                tune,
                "DLSS 5: the evaluation's tuning is the experiment's, not the proof's \
                 (LARP_DLSS5_AUTO_MASK / LARP_DLSS5_TUNE)"
            );
        }
        Knobs { auto_mask, tune }
    })
}

// The run's state: a refusal at either step is final for the run.
const RUNNING: u8 = 0;
const CREATE_REFUSED: u8 = 1;
const EVAL_FAILED: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(RUNNING);

/// Whether the experiment has ended for this run (a refusal, said once
/// where it happened).
pub(crate) fn stopped() -> bool {
    STATE.load(Relaxed) != RUNNING
}

/// Stage 1's single try: `true` for the one caller that is to make it.
pub(crate) fn probe_once() -> bool {
    static TRIED: AtomicBool = AtomicBool::new(false);
    !TRIED.swap(true, Relaxed)
}

/// The core made the feature stage 1 asked for (and it was released
/// again): feature 18 is mapped on this machine.
pub(crate) fn create_made() {
    tracing::info!(
        "DLSS 5: the core made a neural rendering feature (NGX feature 18) and it was released again; \
         stage 1 of LARP_DLSS5 is proven — the model is mapped and loads"
    );
}

/// The core refused the feature: the experiment ends for this run.
pub(crate) fn create_refused(result: u32) {
    STATE.store(CREATE_REFUSED, Relaxed);
    tracing::warn!(
        result = format_args!("{result:#x}"),
        "DLSS 5: the core refused the neural rendering feature (NGX feature 18); \
         the experiment ends for this run and the picture is as it was"
    );
}

/// An evaluation failed: the feature is dropped by the caller and the
/// experiment ends for this run.
pub(crate) fn eval_failed(result: u32) {
    STATE.store(EVAL_FAILED, Relaxed);
    tracing::warn!(
        result = format_args!("{result:#x}"),
        "DLSS 5: a neural rendering evaluation failed; its feature is dropped, \
         the experiment ends for this run and the picture is as it was"
    );
}

/// The first frame a neural rendering evaluation ran on (said once).
pub(crate) fn eval_ran() {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            "DLSS 5: first frame evaluated by neural rendering (NGX feature 18, in place on the upscaler's output)"
        );
    }
}

/// A feature for an output of `output` was made (said once).
pub(crate) fn feature_made(output: [u32; 2]) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::info!(
            output = format_args!("{}x{}", output[0], output[1]),
            "DLSS 5: neural rendering feature made (NGX feature 18)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::stage_of;

    #[test]
    fn the_setting_asks_only_under_the_gate() {
        assert_eq!(super::stage_of_setting(None, true), 0);
        assert_eq!(super::stage_of_setting(Some(false), true), 0);
        assert_eq!(super::stage_of_setting(Some(true), false), 0, "not proven, not on");
        assert_eq!(super::stage_of_setting(Some(true), true), 2, "proven: the evaluation");
    }

    #[test]
    fn knobs_stay_neutral_unless_named() {
        assert!(!super::mask_of(None));
        assert!(!super::mask_of(Some("0")));
        assert!(super::mask_of(Some("1")));
        assert!(super::mask_of(Some("on")));
        assert_eq!(super::tune_of(None), 1.0);
        assert_eq!(super::tune_of(Some("0.5")), 0.5);
        assert_eq!(super::tune_of(Some("0")), 0.0);
        assert_eq!(super::tune_of(Some("9")), 1.0, "out of range is the neutral");
        assert_eq!(super::tune_of(Some("nan")), 1.0);
        assert_eq!(super::tune_of(Some("muito")), 1.0);
    }

    #[test]
    fn stages_are_one_step_at_a_time() {
        assert_eq!(stage_of(None), 0);
        assert_eq!(stage_of(Some("0")), 0);
        assert_eq!(stage_of(Some("off")), 0);
        assert_eq!(stage_of(Some("1")), 1, "the making alone");
        assert_eq!(stage_of(Some("2")), 2, "the making and its evaluation");
        assert_eq!(stage_of(Some("on")), 2);
        assert_eq!(stage_of(Some("3")), 0, "no stage past the evaluation is there to ask for");
    }
}
