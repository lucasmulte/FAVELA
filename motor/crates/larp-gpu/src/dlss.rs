//! NVIDIA DLSS or AMD FSR in place of the title's FidelityFX upscaler
//! (on by default; `LARP_UPSCALER=off` leaves the title as it is).
//!
//! FAVELA (14/12): Intel XeSS Super Resolution is the third answer
//! ([`XESS`], [`crate::xess`]), only where asked for (`upscaler = xess`,
//! `LARP_UPSCALER=xess`): never the default. Where XeSS is not there or
//! gives up, the upscaler asked before it answers ([`asked_upscaler`]).
//!
//! The title calls FidelityFX through four imports of
//! `amd_fidelityfx_loader_xbox.dll`; `apps/larp` puts [`create_context`],
//! [`destroy_context`], [`query`] and [`dispatch`] in their slots, so the
//! console's FidelityFX code never runs. The descriptions are FidelityFX's
//! public API (`ffx_api.h`, `ffx_upscale.h`): a context is an object of
//! ours, made for DLSS or for FSR ([`crate::fsr`]) as the upscaler taken
//! when the title makes it. On a DLSS context the jitter queries are
//! answered as FSR answers them, and a dispatch is a DLSS evaluation
//! recorded into the title's host list where the dispatch stands; on an
//! FSR context both are AMD's runtime's. The title picks the FidelityFX path
//! only on a Series S; `apps/larp` detours its pick, after [`prepare`]
//! or [`crate::fsr::prepare`] said one of the two is ready.
//!
//! Which upscaler answers (the title's own, DLSS or FSR), and at what part
//! of the output size the title renders for DLSS or FSR, is asked for at any
//! time ([`ask_upscaler`], [`ask_scale`]: the layer's settings) and taken up
//! where the title takes up its own
//! settings: at its start and at its frame reset, which makes the
//! render-size targets, the upscaler and its context again from sizes it
//! asks for anew: every reset
//! destroys the title's FidelityFX context and makes it again (its callback
//! 18, "FidelityFX upscaler (FSR)"), so a change between DLSS and FSR is
//! a context of the other kind. The reset's
//! callback that sets those sizes is detoured ([`resetting`]) and what is
//! asked is taken there, so every size the reset reads is the new one and
//! none read before it is; outside a reset the title is answered as it was
//! at the last. A change asks the title for the reset by the request its
//! own settings raise, on the title's render thread as it begins a frame
//! ([`render_frame_begins`]). The thread matters: the render thread tests
//! the request twice at a frame's end, before and after it lets the update
//! thread go on. A reset found at the first test runs while the update
//! thread waits; one found only at the second runs while the update thread
//! builds the next frame, which is then recorded with pointers the reset
//! freed (the cascade shadows' shader instance, for one). Raised on the
//! render thread at its frame's begin, the request is there at the first test.
//!
//! Native (a scale of 1.0, [`NATIVE`]) is three things: DLAA under DLSS,
//! Native AA under FSR, and with neither (the upscaler off) the title's own
//! temporal anti-aliasing at the output's size, by the scale its own
//! upscaler is given in place of its 2/3 ([`own_scale_address`]), taken at
//! the same frame reset. All three are Series X only: on a Series S native
//! is answered as Quality ([`asked_scale`]).
//!
//! FAVELA: on a DLSS context, where Ray Reconstruction is asked for
//! (`LARP_DLSS_RR`, off unless asked) and the frame has its guides
//! ([`crate::rr`]), the dispatch is a Ray Reconstruction evaluation
//! ([`ray_reconstruct`]) in Super Resolution's place; any frame it cannot
//! take is Super Resolution's as before. Ported from skuza-oss/vodka
//! (GPL-3.0; 779af6e4, 08aa0a43, v0.7.0 ad61e457), the port of
//! larpcity/larp PR #930 (wh1te-rgb, Swaizhd).
//!
//! NGX is called by function pointer from the driver's core library
//! (`_nvngx.dll`), not linked: nothing of NVIDIA's is part of this program.
//! Its parameter maps are a C++ interface, called through its table of
//! virtual functions, whose layout is checked at start ([`Layout`]).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D, D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::Interface;

use crate::ngxfiles::{RECOMMENDED, nvidia_default_for, preset_name};
use crate::object::This;

/// FAVELA (16/12): the bilinear pass a frame NGX could not evaluate writes
/// in place of nothing ([`recover`], `LARP_DLSS_RECOVERY`).
mod recovery;

/// FAVELA (23/12): what Super Resolution's call costs on this card with
/// nothing around it.
#[cfg(test)]
mod price;

/// The title's upscaler is answered by DLSS or FSR where the host has one
/// (checked when the title loads; with neither, the title keeps its own).
/// `LARP_UPSCALER=off` leaves the title's own, unhooked.
pub fn wanted() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_UPSCALER").map_or(true, |v| !v.trim().eq_ignore_ascii_case("off")))
}

/// The upscalers: the title's own (TAA2), DLSS, FSR; FAVELA: Intel XeSS.
pub const OWN: u32 = 0;
pub const DLSS: u32 = 1;
pub const FSR: u32 = 2;
pub const XESS: u32 = 3;
/// Asked for: the default ([`ask_upscaler`]).
const DEFAULT: u32 = u32::MAX;

/// What is asked for: the upscaler, and the render size as a part of the
/// output size (an `f32`'s bits).
static ASKED_UPSCALER: AtomicU32 = AtomicU32::new(DEFAULT);
static ASKED_SCALE: AtomicU32 = AtomicU32::new(0x3F00_0000);
/// The most lines the title's last upscaler context renders ([`context_lines`]).
static CONTEXT_LINES: AtomicU32 = AtomicU32::new(0);

/// What the title is answered with: the scale's bits, the upscaler above
/// them ([`UPSCALER_SHIFT`]); nothing until the title first asks.
static TAKEN: AtomicU64 = AtomicU64::new(NOT_TAKEN);
const NOT_TAKEN: u64 = u64::MAX;
const UPSCALER_SHIFT: u32 = 32;

/// Why DLSS, FSR and XeSS, by their number less one, cannot answer in this
/// run.
static MISSING: [OnceLock<String>; 3] = [const { OnceLock::new() }; 3];

/// FAVELA: the last upscaler other than XeSS the title was answered with
/// ([`DEFAULT`] before one): what answers where XeSS is asked for and cannot
/// ([`asked_upscaler`]).
static PREVIOUS: AtomicU32 = AtomicU32::new(DEFAULT);

/// The title's request for its frame reset (`g_frame_reset_request`, a
/// byte), as an address; 0 where the reset is not hooked, and what is asked
/// later than the start is then for the next start.
static RESET_REQUEST: AtomicUsize = AtomicUsize::new(0);

/// The title's render thread tells its frames' begins
/// ([`render_frame_begins`]); without them the request is not raised.
static RENDER_THREAD: AtomicBool = AtomicBool::new(false);

/// Why neither DLSS nor FSR answers in this run, where neither can.
static NOT_USED: OnceLock<String> = OnceLock::new();

/// Both sides of the title's render size are multiples of this: it makes
/// targets of a half, a quarter and a sixteenth of the size rounding down
/// and counts the 16-pixel tiles they hold rounding up.
const GRID: i32 = 16;

/// The most tiles of [`GRID`] pixels a side of the render size has. The
/// title's tiled lighting lists a tile as `y << 8 | x`, with nothing of `x`
/// masked (the console program `b8f3f7979d6bbc50`, which our translation
/// follows): tile 256 of a row is listed as tile 0 of another, so past pixel
/// 4096 no tile is lit (larpcity/larp #6127, #6093).
const MAX_TILES: i32 = 256;

/// Whether `upscaler` can answer in this run.
fn ready(upscaler: u32) -> bool {
    match upscaler {
        DLSS => NGX.get().is_some(),
        FSR => crate::fsr::ready(),
        // (loaded at the first ask: a run that never asks never loads it)
        XESS => MISSING[2].get().is_none() && crate::xess::ready(),
        _ => true,
    }
}

fn name(upscaler: u32) -> &'static str {
    match upscaler {
        DLSS => "DLSS",
        FSR => "FSR",
        XESS => "XeSS",
        _ => "the title's own",
    }
}

/// The upscaler of what is asked or taken.
fn upscaler_of(taken: u64) -> u32 {
    (taken >> UPSCALER_SHIFT) as u32
}

/// The upscaler asked for, as it can answer: the default is DLSS where it
/// is ready, else FSR where it is, else the title's own; one asked that is
/// not ready leaves the title's own ([`status`] says why). FAVELA: XeSS
/// asked and not ready (no runtime, the card refused it, or it gave up)
/// leaves the upscaler asked before it ([`fallback_for_xess`]), said once
/// each time that changes.
fn asked_upscaler() -> u32 {
    match ASKED_UPSCALER.load(Relaxed) {
        DEFAULT => default_upscaler(),
        u if ready(u) => u,
        XESS => {
            let instead = fallback_for_xess(PREVIOUS.load(Relaxed), ready, default_upscaler());
            static SAID: AtomicU32 = AtomicU32::new(u32::MAX);
            if SAID.swap(instead, Relaxed) != instead {
                let why = crate::xess::why_not().or_else(|| why_missing(XESS).map(str::to_owned));
                tracing::warn!(
                    target: "larp_gpu::host",
                    instead = name(instead),
                    why = why.as_deref().unwrap_or("not readied"),
                    "upscaler: XeSS asked for and not there; the upscaler asked before it answers"
                );
            }
            instead
        }
        _ => OWN,
    }
}

/// DLSS where it is ready, else FSR where it is, else the title's own.
fn default_upscaler() -> u32 {
    [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(OWN)
}

/// FAVELA: what answers where XeSS is asked for and cannot: the upscaler the
/// title was answered with before it (`previous`: the title's own, or DLSS
/// or FSR where it is ready), else the default (`default`).
fn fallback_for_xess(previous: u32, ready: impl Fn(u32) -> bool, default: u32) -> u32 {
    match previous {
        OWN => OWN,
        u @ (DLSS | FSR) if ready(u) => u,
        _ => default,
    }
}

fn asked_for() -> u64 {
    u64::from(asked_scale().to_bits()) | u64::from(asked_upscaler()) << UPSCALER_SHIFT
}

/// A render-to-output ratio at or above this is native: DLAA under DLSS
/// ([`perf_quality`]), Native AA under FSR (its render size is the
/// output's), and with neither the title's own temporal anti-aliasing at
/// the output's size ([`own_scale_address`]).
pub const NATIVE: f32 = 0.98;

/// Quality's part of the output size: what a native scale is answered with
/// where the console cannot take it ([`asked_scale`]).
const QUALITY: f32 = 2.0 / 3.0;

/// Whether this run is a Series S (`crate::console`).
fn series_s() -> bool {
    crate::console::current() == crate::console::Console::SeriesS
}

/// Whether a native scale is asked for on a Series S, where it is answered
/// as Quality ([`asked_scale`]).
fn native_refused() -> bool {
    let scale = f32::from_bits(ASKED_SCALE.load(Relaxed));
    scale >= NATIVE && series_s() && resolved_scale(scale, crate::console::current(), asked_upscaler(), SERIES_S_NATIVE_OUTPUT.get().copied()) < NATIVE
}

// Series S DLAA: port of skuza-oss/vodka (GPL-3.0) bc10254c "Release VODKA
// v0.6.2 ... Series S DLAA" (`native_allowed`, `render_pools_ready`, the
// output rectangle for native DLAA). The title's stop at a render of the
// output's size on a Series S is its render pools: with the alias pool and
// the write-combined heap enlarged and the back buffers' block sized for the
// output (`apps/larp` `capacities`, `ui_pool_for_resolution`), DLAA runs
// there too. FAVELA: our output list (16:9 and 16:10 sizes up to 1440 lines),
// and the test variable below.

/// The output a Series S run may render natively at: set once by the host
/// when every pool patch for it held ([`series_s_native_ready`]).
static SERIES_S_NATIVE_OUTPUT: OnceLock<(u32, u32)> = OnceLock::new();

/// The host: the render pools and the back buffers' block of this run were
/// all patched for a `width` x `height` output (vodka's `render_pools_ready`).
pub fn series_s_native_ready(width: u32, height: u32) {
    if SERIES_S_NATIVE_OUTPUT.set((width, height)).is_ok() {
        tracing::info!(target: "larp_gpu::host", width, height, "upscaler: render pools ready for native DLAA on a Series S at this output");
    }
}

/// The variable of the Series S native rule (13/12): `0` keeps the old
/// guard (native always answered as Quality on a Series S); `force` lets it
/// through at any output, pools or not (a test only: the title may stop).
pub const SERIES_S_NATIVE_ENV: &str = "LARP_SERIES_S_NATIVE";

fn series_s_native_env() -> Option<&'static str> {
    static ENV: OnceLock<Option<&'static str>> = OnceLock::new();
    *ENV.get_or_init(|| match std::env::var(SERIES_S_NATIVE_ENV).ok().as_deref().map(str::trim) {
        Some("0") => Some("0"),
        Some(v) if v.eq_ignore_ascii_case("force") => {
            tracing::warn!(target: "larp_gpu::host", "upscaler: {SERIES_S_NATIVE_ENV}=force: native let through on a Series S at any output, a test (the title may stop)");
            Some("force")
        }
        _ => None,
    })
}

/// Native on a Series S only under DLSS (DLAA), at an output of
/// [`series_s_native_output`] (up to 1440 lines) whose pools were all patched (vodka: "Series
/// S needs the enlarged pools even when the output is a stock size. Limit
/// native mode to the output presets through 1440p").
fn native_allowed(console: crate::console::Console, upscaler: u32, output: Option<(u32, u32)>) -> bool {
    console != crate::console::Console::SeriesS || (upscaler == DLSS && output.is_some_and(series_s_native_output))
}

/// The outputs a Series S may render natively at (DLAA), its pools ready:
/// the title's 16:9 sizes up to 2560x1440 and, FAVELA 13/12, 1600x900 and
/// the 16:10 ones up to 1920x1200 (vodka's list; up to 1440 lines, so not
/// 2560x1600 nor the ultrawide ones).
pub fn series_s_native_output((w, h): (u32, u32)) -> bool {
    matches!(
        (w, h),
        (1280, 720) | (1664, 936) | (1920, 1080) | (2560, 1440) | (1600, 900) | (1280, 800) | (1680, 1050) | (1920, 1200)
    )
}

/// The scale a Series S takes: only exactly 1.0 opts into DLAA, where
/// [`native_allowed`]; any other native-ish scale is Quality there.
fn resolved_scale(scale: f32, console: crate::console::Console, upscaler: u32, output: Option<(u32, u32)>) -> f32 {
    if console != crate::console::Console::SeriesS || scale < NATIVE {
        return scale;
    }
    match series_s_native_env() {
        Some("force") => scale,
        Some(_) => QUALITY,
        None if scale == 1.0 && native_allowed(console, upscaler, output) => scale,
        None => QUALITY,
    }
}

/// The scale asked for, as the console can take it. The title asserts
/// (`+0x2219650`) on a Series S rendering at the output's size, so there a
/// native scale (DLAA, FSR Native AA, or the title's own at 100%) is
/// answered as Quality, said once in the log and in the menu ([`status`]).
/// (vodka 5fc8088, "Native / DLAA upscaler mode (Series X only)".)
fn asked_scale() -> f32 {
    let scale = f32::from_bits(ASKED_SCALE.load(Relaxed));
    let resolved = resolved_scale(scale, crate::console::current(), asked_upscaler(), SERIES_S_NATIVE_OUTPUT.get().copied());
    if resolved != scale {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                "upscaler: native on a Series S needs DLSS (DLAA), scale 1.0 and the render pools patched for an output of \
                 the list up to 1440 lines (16:9 up to 2560x1440, 16:10 up to 1920x1200); Quality (0.667) is used instead"
            );
        }
    }
    resolved
}

/// The title's own upscaler's scale (its method `title+0x28f1e70`, which
/// stores 2/3 as an immediate): the part of the output size it renders at
/// on a Series X, where its largest render size is the same.
const TITLE_OWN_SCALE: f32 = 2.0 / 3.0;

/// What the title's own upscaler renders at, an `f32`'s bits read by the
/// title's code: `apps/larp` puts a stub in place of the store of
/// [`TITLE_OWN_SCALE`] that stores this instead ([`own_scale_address`]).
/// The title runs that method each time it asks for its render size (at
/// its start and at every frame reset, right after [`resetting`]), and then
/// makes its largest render size the larger of the scale and its device's
/// floor (2/3 on a Series X), so the render targets follow.
static OWN_SCALE: AtomicU32 = AtomicU32::new(0x3F2A_AAAB);

/// The stub that stores [`OWN_SCALE`] is in place ([`own_scale_hooked`]).
static OWN_HOOKED: AtomicBool = AtomicBool::new(false);

/// The scale the title's own upscaler renders at for what is taken: the
/// output's size (native, its own temporal anti-aliasing at 100%) where the
/// title's own answers and a native scale is taken, else the title's 2/3.
/// (A Series S never takes a native scale: [`asked_scale`].)
fn own_scale_of(taken: u64) -> f32 {
    if upscaler_of(taken) == OWN && f32::from_bits(taken as u32) >= NATIVE { 1.0 } else { TITLE_OWN_SCALE }
}

/// The address of the `f32` (as bits) the title's own upscaler renders at,
/// for the stub `apps/larp` puts over the title's store of 2/3.
pub fn own_scale_address() -> usize {
    OWN_SCALE.as_ptr() as usize
}

/// The stub that gives the title's own upscaler [`OWN_SCALE`] is in place:
/// native without DLSS or FSR can be taken (at the title's first question,
/// which the pick's detour asks, and at every frame reset).
pub fn own_scale_hooked() {
    OWN_HOOKED.store(true, Relaxed);
}

/// What is asked is taken now, if the title has not asked yet: where
/// neither the pick nor the frame reset is hooked (neither DLSS nor FSR
/// can answer), the title's own upscaler is given its scale at the start
/// this way, and only then.
pub fn take_now() {
    let _ = taken();
}

/// Whether the title's own upscaler renders at the output's size (native,
/// its own temporal anti-aliasing) as the title was last told, or as asked
/// before it was told anything.
pub fn own_native() -> bool {
    OWN_HOOKED.load(Relaxed)
        && own_scale_of(match TAKEN.load(Relaxed) {
            NOT_TAKEN => asked_for(),
            taken => taken,
        }) >= NATIVE
}

/// The upscaler that answers as asked now (the menu's choice as this run
/// can take it): [`OWN`], [`DLSS`] or [`FSR`]. For the menu's names of the
/// native mode (the title's own TAA, DLAA, or FSR Native AA).
pub fn asked_kind() -> u32 {
    asked_upscaler()
}

/// Asks for an upscaler: [`OWN`], [`DLSS`], [`FSR`] or [`XESS`]; `None` (or
/// any other number) for the default. From any thread, taken at the title's
/// frame reset (module comment).
pub fn ask_upscaler(which: Option<u32>) {
    let which = which.filter(|w| matches!(*w, OWN | DLSS | FSR | XESS)).unwrap_or(DEFAULT);
    ASKED_UPSCALER.store(which, Relaxed);
}

/// `upscaler` ([`DLSS`], [`FSR`] or [`XESS`]) cannot answer in this run:
/// why, for [`status`].
pub fn missing(upscaler: u32, why: &str) {
    if let Some(slot) = upscaler.checked_sub(1).and_then(|i| MISSING.get(i as usize)) {
        let _ = slot.set(why.to_owned());
    }
}

/// Why `upscaler` cannot answer in this run, where [`missing`] was told.
/// (larpcity/larp f2d29fe, #4191.)
pub(crate) fn why_missing(upscaler: u32) -> Option<&'static str> {
    MISSING.get(upscaler.checked_sub(1)? as usize)?.get().map(String::as_str)
}

/// Asks for a render size of `scale` of the output size (to the title's
/// grid: [`render_size`]); from any thread, taken at the title's frame
/// reset.
pub fn ask_scale(scale: f64) {
    ASKED_SCALE.store((scale as f32).to_bits(), Relaxed);
}

/// The title's frame reset is hooked ([`resetting`] is called from it) and
/// its request is the byte at `request`.
pub fn reset_hooked(request: usize) {
    RESET_REQUEST.store(request, Relaxed);
}

/// The begin of the render thread's frames is hooked
/// ([`render_frame_begins`] is called from it).
pub fn render_thread_hooked() {
    RENDER_THREAD.store(true, Relaxed);
}

/// Neither DLSS nor FSR can answer in this run: why, for [`status`].
pub fn not_used(why: &str) {
    let _ = NOT_USED.set(why.to_owned());
}

/// What is asked for is taken while the title runs.
pub fn live() -> bool {
    NOT_USED.get().is_none() && RESET_REQUEST.load(Relaxed) != 0 && RENDER_THREAD.load(Relaxed)
}

/// FAVELA: whether DLSS is the upscaler asked for, as it can answer (DLSS 5
/// takes its depth and motion vectors from DLSS's dispatches).
pub(crate) fn dlss_asked_for() -> bool {
    NOT_USED.get().is_none() && asked_upscaler() == DLSS
}

/// For the settings menu: how the upscaler stands against what was asked
/// for: which answers (and FSR's version), why one asked is not there, or
/// when what is asked is taken; empty with nothing to say.
pub fn status() -> String {
    let mut said = Vec::new();
    if native_refused() {
        said.push(larp_core::i18n::text("status.native_series_s").to_owned());
    }
    if let Some(why) = NOT_USED.get() {
        said.push(larp_core::i18n::format("status.not_there", &[why]));
        if own_native() {
            said.push(larp_core::i18n::text("status.native_own_answers").to_owned());
        }
        return said.join(" ");
    }
    let asked = ASKED_UPSCALER.load(Relaxed);
    if matches!(asked, DLSS | FSR | XESS) && !ready(asked) {
        let xess_why = if asked == XESS { crate::xess::why_not() } else { None };
        let why = MISSING[asked as usize - 1]
            .get()
            .map(String::as_str)
            .or(xess_why.as_deref())
            .unwrap_or_else(|| larp_core::i18n::text("status.not_readied"));
        said.push(larp_core::i18n::format("status.upscaler_missing", &[&name(asked), &why]));
    }
    match TAKEN.load(Relaxed) {
        taken if taken != NOT_TAKEN && taken != asked_for() => {
            let key = if live() { "status.waits_frame_reset" } else { "status.taken_next_start" };
            said.push(larp_core::i18n::text(key).to_owned());
        }
        taken => {
            let taken = if taken == NOT_TAKEN { asked_for() } else { taken };
            let native = f32::from_bits(taken as u32) >= NATIVE;
            match upscaler_of(taken) {
                DLSS if native => said.push(larp_core::i18n::text("status.dlaa_answers").to_owned()),
                DLSS => said.push(larp_core::i18n::text("status.dlss_answers").to_owned()),
                FSR => {
                    said.push(match crate::fsr::version() {
                        Some(v) => larp_core::i18n::format("status.fsr_version_answers", &[&v]),
                        None => larp_core::i18n::text("status.fsr_answers").to_owned(),
                    });
                    if native {
                        said.push(larp_core::i18n::text("status.fsr_native_aa").to_owned());
                    }
                }
                XESS => said.push(larp_core::i18n::format(
                    "status.xess_answers",
                    &[
                        &crate::xess::version().unwrap_or_else(|| "?".to_owned()),
                        &crate::xess::preset_now().unwrap_or(if native { "native anti-aliasing" } else { "?" }),
                    ],
                )),
                _ if native && OWN_HOOKED.load(Relaxed) => {
                    said.push(larp_core::i18n::text("status.native_own_answers").to_owned())
                }
                _ if native => said.push(larp_core::i18n::text("status.native_own_unhooked").to_owned()),
                _ => said.push(larp_core::i18n::text("status.own_two_thirds").to_owned()),
            }
        }
    }
    said.join(" ")
}

/// What the title is answered with: at its first question what is asked,
/// from then on what its last frame reset took ([`resetting`]).
fn taken() -> u64 {
    let asked = asked_for();
    match TAKEN.compare_exchange(NOT_TAKEN, asked, Relaxed, Relaxed) {
        Ok(_) => {
            OWN_SCALE.store(own_scale_of(asked).to_bits(), Relaxed);
            note_previous(upscaler_of(asked));
            asked
        }
        Err(taken) => taken,
    }
}

/// How long what is asked stands unchanged, with the menu open, before the
/// title's frame reset is asked for: the arrows go through several modes on
/// the way to one, and each of them reset the title's frame.
const CHOICE_STANDS: std::time::Duration = std::time::Duration::from_millis(700);

/// What the menu asks for that the title has not taken yet, and since when.
struct Choice {
    asked: u64,
    since: Option<std::time::Instant>,
}

impl Choice {
    /// Whether the title is to take `asked` in place of `taken` now: once it
    /// stood for [`CHOICE_STANDS`], or at once where no menu is `open`.
    fn stands(&mut self, taken: u64, asked: u64, now: std::time::Instant, open: impl FnOnce() -> bool) -> bool {
        if taken == asked {
            self.since = None;
            return false;
        }
        let since = match self.since {
            Some(since) if self.asked == asked => since,
            _ => now,
        };
        *self = Choice { asked, since: Some(since) };
        now.saturating_duration_since(since) >= CHOICE_STANDS || !open()
    }
}

/// The title's render thread begins a frame: while what is asked is not
/// what the title was answered with, its request for the frame reset is
/// raised, here and on this thread so that the frame's end finds it at its
/// first test (module comment), and at every frame until the reset has
/// taken it. Not while the choice is still being made ([`Choice`]): each
/// reset is a pause of about a second of the title's.
pub fn render_frame_begins() {
    static CHOICE: Mutex<Choice> = Mutex::new(Choice { asked: 0, since: None });
    let request = RESET_REQUEST.load(Relaxed);
    let taken = TAKEN.load(Relaxed);
    let asked = asked_for();
    if request != 0
        && taken != NOT_TAKEN
        && CHOICE.lock().unwrap_or_else(|e| e.into_inner()).stands(taken, asked, std::time::Instant::now(), crate::menu::opened)
    {
        // SAFETY: the title's global in its mapped image, a byte its own
        // code sets to 1 (`frame_reset_request`) and reads on its update
        // and render threads.
        unsafe { (request as *mut u8).write_volatile(1) };
    }
}

/// The upscaler that answers as the title was last told, or as asked
/// before it was told anything (for the settings menu): [`OWN`], [`DLSS`]
/// or [`FSR`].
pub(crate) fn upscaler() -> u32 {
    upscaler_of(match TAKEN.load(Relaxed) {
        NOT_TAKEN => asked_for(),
        taken => taken,
    })
}

/// FAVELA (20/12), for F9's panel: the upscaler the title was last told of,
/// and the part of the output's side it draws; none before its first question.
pub(crate) fn mode_now() -> Option<(u32, f32)> {
    let taken = TAKEN.load(Relaxed);
    if taken == NOT_TAKEN {
        return None;
    }
    Some(match upscaler_of(taken) {
        OWN if OWN_HOOKED.load(Relaxed) => (OWN, f32::from_bits(OWN_SCALE.load(Relaxed))),
        OWN => (OWN, TITLE_OWN_SCALE),
        which => (which, f32::from_bits(taken as u32)),
    })
}

/// For the frame line: the upscaler the title was last told of and the part
/// of the output's side it draws (`; upscaler dlss 0.667`); empty before.
pub(crate) fn mode_line() -> String {
    mode_now().map_or_else(String::new, |(_, scale)| format!("; upscaler {} {scale:.3}", word_now()))
}

/// DLSS or FSR answers as the title was last told, or as asked before it
/// was told anything (for the settings menu).
pub(crate) fn on() -> bool {
    upscaler() != OWN
}

/// Whether an external PC upscaler (DLSS, FSR, or DittoSR) is enabled and
/// ready to answer instead of the title's built-in temporal upscaler.
pub fn external_active() -> bool {
    NOT_USED.get().is_none() && upscaler_of(asked_for()) != OWN
}

/// The most lines the title's upscaler context renders (its maximum render size, not a frame's,
/// which a dynamic resolution moves), kept while the title makes the next; 0 before the first.
pub fn context_lines() -> u32 {
    CONTEXT_LINES.load(Relaxed)
}

/// The title's frame reset is about to set its output and render size, the
/// first thing it makes again: what is asked is taken from here on.
pub fn resetting() {
    crate::slotfree::frame_reset();
    let asked = asked_for();
    let was = TAKEN.swap(asked, Relaxed);
    note_previous(upscaler_of(asked));
    let own = own_scale_of(asked);
    OWN_SCALE.store(own.to_bits(), Relaxed);
    if was != asked {
        tracing::info!(
            upscaler = name(upscaler_of(asked)),
            scale = f32::from_bits(asked as u32),
            own_scale = if OWN_HOOKED.load(Relaxed) { own } else { TITLE_OWN_SCALE },
            "upscaler: the settings' choice taken at the title's frame reset"
        );
    }
}

/// FAVELA: an upscaler taken other than XeSS is the one XeSS falls back to
/// ([`PREVIOUS`]).
fn note_previous(upscaler: u32) {
    if upscaler != XESS {
        PREVIOUS.store(upscaler, Relaxed);
    }
}

/// DLSS or FSR answers in place of the title's own upscaler (for the
/// detour of its pick): the layer answers the title's FidelityFX path.
pub fn answers() -> bool {
    upscaler_of(taken()) != OWN
}

/// The render size on the path DLSS or FSR answers for an output of `width` x
/// `height`: each side the scale taken of the output's, to the nearest
/// line of the title's grid ([`GRID`]) that is not past the output's; at
/// native the output's own size ([`scaled_size`]).
pub fn render_size(width: i32, height: i32) -> (i32, i32) {
    let selected = taken();
    let mut scale = f32::from_bits(selected as u32);
    // (vodka bc10254c: a changed or substituted output never inherits
    // another size's permission to render natively on a Series S.)
    if scale == 1.0 && series_s() && series_s_native_env().is_none() && SERIES_S_NATIVE_OUTPUT.get().copied() != Some((width as u32, height as u32)) {
        scale = QUALITY;
    }
    let lit = lit_scale(width, height, scale);
    let size = scaled_size(width, height, lit, upscaler_of(selected));
    if lit < scale {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                asked = scale,
                scale = lit,
                output = format_args!("{width}x{height}"),
                render = format_args!("{}x{}", size.0, size.1),
                "upscaler: the render size is held to 4096 pixels a side, the most the title's tiled lighting reaches \
                 (said once)"
            );
        }
    }
    size
}

/// `scale`, or the largest one that keeps both sides of the render size
/// within [`MAX_TILES`] tiles: one scale for the two, so the picture keeps
/// its shape. Outputs of 4096 pixels a side or less keep `scale`.
fn lit_scale(width: i32, height: i32, scale: f32) -> f32 {
    let longest = width.max(height).max(1);
    if longest <= MAX_TILES * GRID {
        return scale;
    }
    scale.min((f64::from(MAX_TILES * GRID) / f64::from(longest)) as f32)
}

/// FAVELA (20/12): the size the title draws at for an output of `output`, for the benchmark's
/// result: its last upscaler dispatch's, else what it is answered with; with the title's own
/// temporal filter, its own scale.
pub(crate) fn render_now(output: (u32, u32)) -> Option<(u32, u32)> {
    if output.0 == 0 || output.1 == 0 {
        return None;
    }
    // (Read only: what the title is answered with is fixed by its own first question.)
    let taken = TAKEN.load(Relaxed);
    if taken == NOT_TAKEN {
        return None;
    }
    if upscaler_of(taken) != OWN {
        let seen = [0, 1].map(|i| SIZES[i].load(Relaxed));
        if seen[0] != 0 && seen[1] != 0 {
            return Some((seen[0], seen[1]));
        }
        let (w, h) = render_size(output.0 as i32, output.1 as i32);
        return Some((w as u32, h as u32));
    }
    let scale = if OWN_HOOKED.load(Relaxed) { f32::from_bits(OWN_SCALE.load(Relaxed)) } else { TITLE_OWN_SCALE };
    let (w, h) = scaled_size(output.0 as i32, output.1 as i32, scale, OWN);
    Some((w as u32, h as u32))
}

/// FAVELA (20/12): what upscales now, in a word.
pub(crate) fn word_now() -> &'static str {
    let taken = TAKEN.load(Relaxed);
    match upscaler_of(if taken == NOT_TAKEN { asked_for() } else { taken }) {
        DLSS => "dlss",
        FSR => "fsr",
        XESS => "xess",
        _ => "game",
    }
}

/// Each side the scale of the output's, to the nearest line of the title's
/// grid ([`GRID`]) not past the output's; native (DLAA, FSR Native AA) uses
/// the output rectangle itself, 1080-line outputs too (vodka bc10254c for
/// DLSS; larpcity/larp #6803 for every upscaler: the grid line below 1080
/// is 1072, and native was upscaled by 8 lines). `_upscaler` stays for the
/// callers and tests that name one.
fn scaled_size(width: i32, height: i32, scale: f32, _upscaler: u32) -> (i32, i32) {
    let unit = if scale == 1.0 { 1 } else { GRID };
    let side = |output: i32| {
        let lines = (f64::from(output) * f64::from(scale) / f64::from(unit) + 0.5).floor() as i32;
        lines.min(output / unit).max(1) * unit
    };
    (side(width), side(height))
}

// FidelityFX API constants (`ffx_api.h`, `ffx_upscale.h`).
const FFX_OK: u32 = 0;
const FFX_ERROR: u32 = 1;
const FFX_UNKNOWN_DESCTYPE: u32 = 2;
const FFX_PARAMETER: u32 = 6;
const CREATE_UPSCALE: u64 = 0x0001_0000;
const DISPATCH_UPSCALE: u64 = 0x0001_0001;
const QUERY_PHASE_COUNT: u64 = 0x0001_0004;
const QUERY_JITTER_OFFSET: u64 = 0x0001_0005;
const QUERY_GPU_MEMORY: u64 = 0x0001_0008;
/// `FFX_UPSCALE_ENABLE_*` create flags.
const FFX_HDR: u32 = 1 << 0;
const FFX_DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const FFX_MV_JITTERED: u32 = 1 << 2;
pub(crate) const FFX_DEPTH_INVERTED: u32 = 1 << 3;
const FFX_AUTO_EXPOSURE: u32 = 1 << 5;

// NGX constants (`nvsdk_ngx_defs.h`).
const NGX_VERSION_API: u32 = 0x15;
const NGX_ENGINE_CUSTOM: i32 = 0;
const NGX_FEATURE_SUPER_SAMPLING: i32 = 1;
/// FAVELA: `NVSDK_NGX_Feature_RayReconstruction` (`nvsdk_ngx_defs.h`), the
/// model `nvngx_dlssd.dll` ([`crate::rr`]).
const NGX_FEATURE_RAY_RECONSTRUCTION: i32 = 13;
/// FAVELA: DLSS 5's neural rendering feature, the one the Streamline
/// plugin's backend runs (its `DLSSNR.*` parameters;
/// `docs/dlss5-design.md`). The public `nvsdk_ngx_defs.h` enum this
/// list is mirrored from does not name it; the plugin's own strings
/// and its create call do (18).
const NGX_FEATURE_NEURAL_RENDERING: i32 = 18;
/// `NVSDK_NGX_Result_Success`.
const NGX_SUCCESS: u32 = 0x1;
const DLSS_IS_HDR: i32 = 1 << 0;
const DLSS_MV_LOW_RES: i32 = 1 << 1;
const DLSS_MV_JITTERED: i32 = 1 << 2;
const DLSS_DEPTH_INVERTED: i32 = 1 << 3;
const DLSS_AUTO_EXPOSURE: i32 = 1 << 6;

/// `NVSDK_NGX_SUCCEED`.
pub(crate) fn succeeded(result: u32) -> bool {
    result & 0xFFF0_0000 != 0xBAD0_0000
}

// The core's exports (`nvsdk_ngx.h`; `__cdecl`, the Win64 convention).
type InitProjectId = unsafe extern "C" fn(
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
    data_path: *const u16,
    device: *mut c_void,
    version: u32,
    info: *const CommonInfo,
) -> u32;
pub(crate) type GetParams = unsafe extern "C" fn(out: *mut *mut Params) -> u32;
pub(crate) type DestroyParams = unsafe extern "C" fn(params: *mut Params) -> u32;
pub(crate) type CreateFeature =
    unsafe extern "C" fn(list: *mut c_void, feature: i32, params: *mut Params, handle: *mut *mut c_void) -> u32;
pub(crate) type EvaluateFeature =
    unsafe extern "C" fn(list: *mut c_void, handle: *const c_void, params: *const Params, progress: *const c_void) -> u32;
pub(crate) type ReleaseFeature = unsafe extern "C" fn(handle: *mut c_void) -> u32;
/// `NVSDK_NGX_UpdateFeature`: asks NVIDIA's update service for a feature's
/// newest model (`nvsdk_ngx.h`; the application named as at init).
type UpdateFeature = unsafe extern "C" fn(application: *const ApplicationId, feature: i32) -> u32;

/// `NVSDK_NGX_ProjectIdDescription`.
#[repr(C)]
#[derive(Clone, Copy)]
struct ProjectId {
    project: *const u8,
    engine: i32,
    engine_version: *const u8,
}

/// `NVSDK_NGX_Application_Identifier`'s union.
#[repr(C)]
#[derive(Clone, Copy)]
union ApplicationIdOf {
    project: ProjectId,
    /// The other member (an identifier NVIDIA hands out), for the size.
    #[allow(dead_code)]
    application: u64,
}

/// `NVSDK_NGX_Application_Identifier`.
#[repr(C)]
struct ApplicationId {
    kind: i32,
    of: ApplicationIdOf,
}

/// `NVSDK_NGX_Application_Identifier_Type_Project_Id`.
const APPLICATION_BY_PROJECT: i32 = 1;
/// A project identifier of ours (GUID form), engine "custom": the one NGX's
/// init and its update requests name.
const PROJECT: &std::ffi::CStr = c"6e0c1f52-5b0a-4c1e-9d63-2f1a7c9b4d10";
const ENGINE_VERSION: &std::ffi::CStr = c"1.0";
type LogCallback = unsafe extern "C" fn(message: *const u8, level: u32, feature: i32);

/// `NVSDK_NGX_FeatureCommonInfo`.
#[repr(C)]
struct CommonInfo {
    paths: *const *const u16,
    path_count: u32,
    internal: *mut c_void,
    log: Option<LogCallback>,
    log_level: u32,
    other_sinks_off: bool,
}

/// `NVSDK_NGX_Parameter`: a C++ object, its virtual function table first.
#[repr(C)]
pub(crate) struct Params {
    vtable: *const usize,
}

/// Where each `Set` and `Get` overload of `NVSDK_NGX_Parameter` is in its
/// table. Declared: `Set` for u64, f32, f64, u32, i32, D3D11, D3D12,
/// pointer, the same eight `Get`, then `Reset`. MSVC places the overloads
/// of one name in reverse order of declaration; which layout the core has
/// is found at start ([`probe`]).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    set_u32: usize,
    set_i32: usize,
    set_f32: usize,
    set_d3d12: usize,
    set_pointer: usize,
    get_u32: usize,
    get_i32: usize,
    get_f32: usize,
    name: &'static str,
}

const LAYOUTS: [Layout; 2] = [
    Layout {
        set_u32: 4,
        set_i32: 3,
        set_f32: 6,
        set_d3d12: 1,
        set_pointer: 0,
        get_u32: 12,
        get_i32: 11,
        get_f32: 14,
        name: "overloads in reverse order",
    },
    Layout {
        set_u32: 3,
        set_i32: 4,
        set_f32: 1,
        set_d3d12: 6,
        set_pointer: 7,
        get_u32: 11,
        get_i32: 12,
        get_f32: 9,
        name: "overloads in declared order",
    },
];

/// A parameter map of NGX's and the layout of its table.
#[derive(Clone, Copy)]
pub(crate) struct Map {
    pub(crate) params: *mut Params,
    pub(crate) layout: Layout,
}

impl Map {
    fn slot(&self, index: usize) -> usize {
        // SAFETY: a live map from the core; its table has 17 entries and
        // every index here is below that.
        unsafe { (*self.params).vtable.add(index).read() }
    }

    pub(crate) fn set_u32(&self, name: &std::ffi::CStr, value: u32) {
        // SAFETY: the table's entry for this overload ([`Layout`]).
        let f: unsafe extern "C" fn(*mut Params, *const u8, u32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_u32)) };
        // SAFETY: a live map and a terminated name.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_i32(&self, name: &std::ffi::CStr, value: i32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, i32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_i32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_f32(&self, name: &std::ffi::CStr, value: f32) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, f32) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_f32)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    pub(crate) fn set_resource(&self, name: &std::ffi::CStr, value: *mut c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *mut c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_d3d12)) };
        // SAFETY: as `set_u32`; NGX holds no reference to the resource.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// A pointer the feature reads at its evaluation (a matrix): it must stay
    /// valid until then.
    pub(crate) fn set_pointer(&self, name: &std::ffi::CStr, value: *const c_void) {
        // SAFETY: as `set_u32`.
        let f: unsafe extern "C" fn(*mut Params, *const u8, *const c_void) =
            unsafe { std::mem::transmute(self.slot(self.layout.set_pointer)) };
        // SAFETY: as `set_u32`.
        unsafe { f(self.params, name.as_ptr().cast(), value) };
    }

    /// A `Get` overload into eight bytes (wider than any of the kinds read).
    fn get(&self, index: usize, name: &std::ffi::CStr) -> Option<u64> {
        let mut out = 0u64;
        // SAFETY: the table's entry; every overload takes a pointer to at
        // most eight bytes.
        let f: unsafe extern "C" fn(*const Params, *const u8, *mut u64) -> u32 =
            unsafe { std::mem::transmute(self.slot(index)) };
        // SAFETY: a live map, a terminated name and eight writable bytes.
        let result = unsafe { f(self.params, name.as_ptr().cast(), &mut out) };
        succeeded(result).then_some(out)
    }

    pub(crate) fn get_i32(&self, name: &std::ffi::CStr) -> Option<i32> {
        self.get(self.layout.get_i32, name).map(|v| v as u32 as i32)
    }

    pub(crate) fn get_u32(&self, name: &std::ffi::CStr) -> Option<u32> {
        self.get(self.layout.get_u32, name).map(|v| v as u32)
    }
}

/// The core's functions and what init gave.
pub(crate) struct Ngx {
    pub(crate) capability: GetParams,
    pub(crate) allocate: GetParams,
    pub(crate) destroy: DestroyParams,
    pub(crate) create: CreateFeature,
    pub(crate) evaluate: EvaluateFeature,
    pub(crate) release: ReleaseFeature,
    /// `NVSDK_NGX_UpdateFeature`, where the core has it.
    update: Option<UpdateFeature>,
    pub(crate) layout: Layout,
    preset: u32,
    negate_jitter: bool,
    /// FAVELA: NGX says Ray Reconstruction is there, and its model's file is
    /// where NGX looks ([`rr_runtime_present`]).
    rr_available: bool,
}

// SAFETY: function pointers into the core, and plain values.
unsafe impl Send for Ngx {}
// SAFETY: as above; calls into NGX go under [`LOCK`].
unsafe impl Sync for Ngx {}

static NGX: OnceLock<Ngx> = OnceLock::new();

/// NGX, once [`prepare`] made it ready.
pub(crate) fn ngx() -> Option<&'static Ngx> {
    NGX.get()
}

/// FAVELA: whether NGX can make a Ray Reconstruction feature in this run
/// ([`crate::rr`]): NGX is ready, says the feature is available, and the
/// model's file is there.
pub fn rr_available() -> bool {
    NGX.get().is_some_and(|ngx| ngx.rr_available)
}

/// FAVELA: whether Ray Reconstruction's model is where NGX would find it:
/// loaded already (the driver's or an interposer's), in the model folder
/// given to NGX, or beside the program. From skuza-oss/vodka 779af6e4.
fn rr_runtime_present(model: Option<&str>) -> bool {
    const DLL: &str = "nvngx_dlssd.dll";
    let name = wide(DLL);
    // SAFETY: a terminated name; the handle is not kept.
    let loaded = unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(name.as_ptr()) };
    !loaded.is_null()
        || model.is_some_and(|dir| std::path::Path::new(dir).join(DLL).is_file())
        || std::env::current_exe().ok().is_some_and(|exe| exe.with_file_name(DLL).is_file())
        || std::path::Path::new(DLL).is_file()
}

/// NGX's calls are not thread-safe: every one goes under this.
static LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// A UTF-16 string, terminated.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// The folders the registry names for NGX's core, in the order NVIDIA's
/// own loader reads them (`nvsdk_ngx_loader.h`): the driver's keys (a
/// driver installed into the driver store), then the older location, which
/// is the one Wine and Proton set. The loader's first source, a query of
/// the adapter for the same path, is not made.
fn core_folders() -> Vec<String> {
    [
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\Parameters\NGXCore", "NGXPath"),
        (r"SYSTEM\CurrentControlSet\Services\nvlddmkm\NGXCore", "NGXPath"),
        (r"SOFTWARE\NVIDIA Corporation\Global\NGXCore", "FullPath"),
    ]
    .into_iter()
    .filter_map(|(key, value)| registry_text(key, value))
    .collect()
}

/// A text value under `HKEY_LOCAL_MACHINE`.
fn registry_text(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let key = wide(key);
    let value = wide(value);
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: terminated strings and a buffer of `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

/// Loads NGX's core: from the registry's folders, else by name.
fn load_core() -> Result<(usize, String), String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let mut tried = Vec::new();
    let named = core_folders().into_iter().map(|folder| format!(r"{}\_nvngx.dll", folder.trim_end_matches('\\')));
    for path in named.chain(["_nvngx.dll".to_owned(), "nvngx.dll".to_owned()]) {
        let w = wide(&path);
        // SAFETY: a terminated path.
        let module = unsafe { LoadLibraryW(w.as_ptr()) };
        if !module.is_null() {
            return Ok((module as usize, path));
        }
        tried.push(path);
    }
    Err(format!("no NGX core ({})", tried.join(", ")))
}

fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a terminated name.
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the NGX core has no {}", name.to_string_lossy())),
    }
}

/// FAVELA (23/12): `LARP_DLSS_SAY_MODEL`: NGX's log is read for the preset
/// the driver runs in place of the one asked ([`say_driver_model`]); off by
/// default. Read once.
fn say_model() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LARP_DLSS_SAY_MODEL").ok().as_deref()))
}

/// The preset the driver ran Super Resolution's last feature with in place
/// of the one asked; [`RECOMMENDED`]: none that is known.
static DRIVER_PRESET: AtomicU32 = AtomicU32::new(RECOMMENDED);

/// FAVELA (23/12): the letter of the preset the driver runs Super Resolution
/// with in place of the one asked (NVIDIA App's DLSS override, or a driver
/// profile). None where it runs the one asked, and where nobody looks
/// (`LARP_DLSS_SAY_MODEL` off).
pub fn driver_model() -> Option<String> {
    Some(DRIVER_PRESET.load(Relaxed)).filter(|&preset| preset != RECOMMENDED).map(preset_name)
}

/// Says the preset the driver put in place of the one asked, where `line` of
/// NGX's log reports one: "DLSS: feature made" only knows the one asked.
fn say_driver_model(line: &str) {
    let Some(report) = crate::ngxfiles::override_report(line) else { return };
    let Some(preset) = report.preset() else { return };
    if report.feature == "SuperSampling" {
        DRIVER_PRESET.store(preset, Relaxed);
    }
    tracing::info!(
        feature = report.feature,
        "DLSS: the driver runs preset {} in place of the one asked (NVIDIA App's DLSS override or a driver profile)",
        preset_name(preset)
    );
}

/// NGX's own log lines (`LARP_DLSS_LOG=1`, `LARP_DLSS_SAY_MODEL=1`).
unsafe extern "C" fn ngx_log(message: *const u8, _level: u32, _feature: i32) {
    if message.is_null() {
        return;
    }
    // SAFETY: NGX passes a terminated string, valid for the call.
    let text = unsafe { std::ffi::CStr::from_ptr(message.cast()) };
    let text = text.to_string_lossy();
    tracing::debug!("NGX: the library says: {}", text.trim_end());
    if say_model() {
        say_driver_model(text.trim_end());
    }
}

/// Which layout the core's parameter maps have: an integer and a float set
/// and read back on a map of its own. None if neither layout reads them.
fn probe(allocate: GetParams, destroy: DestroyParams) -> Option<Layout> {
    for layout in LAYOUTS {
        let mut params = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        if !succeeded(unsafe { allocate(&mut params) }) || params.is_null() {
            return None;
        }
        let map = Map { params, layout };
        map.set_u32(c"larp.probe.u32", 0x1234_5678);
        map.set_f32(c"larp.probe.f32", 2.5);
        let whole = map.get_u32(c"larp.probe.u32") == Some(0x1234_5678)
            && map.get(layout.get_f32, c"larp.probe.f32").map(|v| v as u32) == Some(2.5f32.to_bits());
        // SAFETY: a map from `allocate`.
        unsafe { destroy(params) };
        if whole {
            return Some(layout);
        }
    }
    None
}

/// Makes NGX ready on the host device, before the title runs: loads the
/// core, initialises it with a project identifier, asks whether DLSS is
/// there and checks the parameter maps' layout. Ok: the line to print;
/// Err: why DLSS is not used.
pub fn prepare() -> Result<String, String> {
    let _zone = larp_tracy::zone!("upscaler: prepare");
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let (module, core) = load_core()?;
    let init = export(module, c"NVSDK_NGX_D3D12_Init_ProjectID")?;
    let get_capability = export(module, c"NVSDK_NGX_D3D12_GetCapabilityParameters")?;
    let allocate = export(module, c"NVSDK_NGX_D3D12_AllocateParameters")?;
    let destroy = export(module, c"NVSDK_NGX_D3D12_DestroyParameters")?;
    let create = export(module, c"NVSDK_NGX_D3D12_CreateFeature")?;
    let evaluate = export(module, c"NVSDK_NGX_D3D12_EvaluateFeature")?;
    let release = export(module, c"NVSDK_NGX_D3D12_ReleaseFeature")?;
    // FAVELA: only Frame Warp asks for an update (`crate::framewarp`); a
    // core without the export leaves DLSS as it is.
    let update = export(module, c"NVSDK_NGX_UpdateFeature").ok();
    // SAFETY: the core's exports, of these signatures (`nvsdk_ngx.h`).
    let (init, get_capability, allocate, destroy, create, evaluate, release): (
        InitProjectId,
        GetParams,
        GetParams,
        DestroyParams,
        CreateFeature,
        EvaluateFeature,
        ReleaseFeature,
    ) = unsafe {
        (
            std::mem::transmute::<usize, InitProjectId>(init),
            std::mem::transmute::<usize, GetParams>(get_capability),
            std::mem::transmute::<usize, GetParams>(allocate),
            std::mem::transmute::<usize, DestroyParams>(destroy),
            std::mem::transmute::<usize, CreateFeature>(create),
            std::mem::transmute::<usize, EvaluateFeature>(evaluate),
            std::mem::transmute::<usize, ReleaseFeature>(release),
        )
    };
    // The models' folder, searched after the program's own: `LARP_DLSS_PATH`,
    // or one put together of the components' own (`crate::ngxfiles`).
    let picked = crate::ngxfiles::picked();
    let model = picked.folder.as_ref().map(|f| f.to_string_lossy().into_owned());
    // FAVELA: and the folder of Frame Warp's component, where it is checked
    // NVIDIA's and in a folder NGX would not search (`crate::framewarp`).
    let latewarp = crate::framewarp::ngx_folder().map(|f| f.to_string_lossy().into_owned());
    // DLSS 5: the folder its model lies in, only where it runs (`crate::nr_final`).
    let neural = crate::nr_final::folder().map(|f| f.to_string_lossy().into_owned());
    // Kept for the run: NGX may look in the folders after init returns.
    let paths: &'static [*const u16] = Box::leak(
        model
            .iter()
            .chain(latewarp.iter())
            .chain(neural.iter())
            .map(|p| Box::leak(wide(p).into_boxed_slice()).as_ptr())
            .collect(),
    );
    let log = std::env::var_os("LARP_DLSS_LOG").is_some_and(|v| v == "1") || say_model();
    let info: &'static CommonInfo = Box::leak(Box::new(CommonInfo {
        paths: if paths.is_empty() { std::ptr::null() } else { paths.as_ptr() },
        path_count: paths.len() as u32,
        internal: std::ptr::null_mut(),
        log: log.then_some(ngx_log as LogCallback),
        log_level: u32::from(log),
        other_sinks_off: false,
    }));
    // NGX writes its own files (logs) under this folder.
    let data = wide(&std::env::temp_dir().to_string_lossy());
    // SAFETY: the export, with terminated strings, the live host device and
    // an information block that outlives the call.
    let result = unsafe {
        init(
            PROJECT.as_ptr().cast(),
            NGX_ENGINE_CUSTOM,
            ENGINE_VERSION.as_ptr().cast(),
            data.as_ptr(),
            host.device.as_raw(),
            NGX_VERSION_API,
            info,
        )
    };
    if !succeeded(result) {
        return Err(format!("NGX init refused ({result:#x}; core {core})"));
    }
    let layout = probe(allocate, destroy).ok_or("NGX's parameter maps have neither known layout")?;
    let mut caps = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { get_capability(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout };
    let available = map.get_i32(c"SuperSampling.Available");
    let old_driver = map.get_i32(c"SuperSampling.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"SuperSampling.FeatureInitResult");
    // FAVELA: Ray Reconstruction (`crate::rr`), asked of the same map.
    let rr_capable = map.get_i32(c"SuperSamplingDenoising.Available");
    let rr_available = rr_capable == Some(1) && rr_runtime_present(model.as_deref());
    // SAFETY: a map from `get_capability`, which the caller destroys.
    unsafe { destroy(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err("DLSS needs a newer driver".to_owned());
    }
    if available != Some(1) {
        return Err(format!(
            "DLSS is not available (SuperSampling.Available {available:?}, FeatureInitResult {init_result:?}; \
             model folder {})",
            model.as_deref().unwrap_or("none: LARP_DLSS_PATH unset")
        ));
    }
    let preset = picked.sr_preset;
    let negate_jitter = std::env::var("LARP_DLSS_JITTER").as_deref() == Ok("negate");
    let _ = NGX.set(Ngx {
        capability: get_capability,
        allocate,
        destroy,
        create,
        evaluate,
        release,
        // SAFETY: the export, of this signature (`nvsdk_ngx.h`).
        update: update.map(|f| unsafe { std::mem::transmute::<usize, UpdateFeature>(f) }),
        layout,
        preset,
        negate_jitter,
        rr_available,
    });
    tracing::info!(
        target: "larp_gpu::host",
        "Ray Reconstruction: {} (NGX SuperSamplingDenoising.Available {rr_capable:?}, nvngx_dlssd.dll {}); {}          (ray_reconstruction / LARP_DLSS_RR)",
        if rr_available { "available" } else { "not available" },
        if rr_runtime_present(model.as_deref()) { "found" } else { "not found" },
        if crate::rr::asked() { "asked for" } else { "off" },
    );
    Ok(format!(
        "NGX core {core}, model folder {}{}, preset {}, parameter maps with {}{}",
        model.as_deref().unwrap_or("none (the program's own)"),
        latewarp.as_deref().map(|f| format!(", Frame Warp's folder {f}")).unwrap_or_default(),
        preset_name(preset),
        layout.name,
        if negate_jitter { ", jitter negated (LARP_DLSS_JITTER=negate)" } else { "" }
    ) + &format!("; {}", picked.line))
}

/// FAVELA: asks NVIDIA's update service, through NGX, for `feature`'s newest
/// model (`NVSDK_NGX_UpdateFeature`, the application named as at init). The
/// driver fetches it in the background into its own models folder. Err: why
/// it was not asked, or what NGX answered.
pub(crate) fn update_feature(feature: i32) -> Result<(), String> {
    let ngx = ngx().ok_or("NGX is not ready")?;
    let update = ngx.update.ok_or("the NGX core has no NVSDK_NGX_UpdateFeature")?;
    let application = ApplicationId {
        kind: APPLICATION_BY_PROJECT,
        of: ApplicationIdOf {
            project: ProjectId {
                project: PROJECT.as_ptr().cast(),
                engine: NGX_ENGINE_CUSTOM,
                engine_version: ENGINE_VERSION.as_ptr().cast(),
            },
        },
    };
    let result = {
        let _held = lock();
        // SAFETY: the export, with an identifier whose strings are static.
        unsafe { update(&application, feature) }
    };
    if succeeded(result) { Ok(()) } else { Err(format!("NVSDK_NGX_UpdateFeature returned {result:#x}")) }
}

/// The title's mode pick went through the detour: `picked` is what the
/// title's function gave, `answered` what the title is told.
pub fn mode_picked(picked: u32, answered: u32) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if picked != answered && !SAID.swap(true, Relaxed) {
        tracing::debug!(picked, answered, "upscaler: the title's mode pick answered with FidelityFX in place of its own, run by DLSS or FSR");
    }
    FORCED.fetch_add(u64::from(picked != answered), Relaxed);
}

/// A DLSS feature and the parameter map it is evaluated with. Released
/// when the last share goes: the context's, and each host list's that
/// evaluated it ([`crate::host::HostList::hold`]), let go once it has run.
struct Feature {
    handle: usize,
    params: usize,
    /// Render and output size it was made for.
    render: [u32; 2],
    output: [u32; 2],
    /// Made to find the exposure itself (the context's flag, or a dispatch
    /// without an exposure texture).
    auto_exposure: bool,
    /// FAVELA: none for Super Resolution; for Ray Reconstruction whether it
    /// was made for the roughness packed in the normals' alpha.
    packed: Option<bool>,
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let _held = lock();
        // SAFETY: a handle and a map from the core, used by nothing that is
        // still to run (every list that evaluated it held a share).
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = format_args!("{result:#x}"), "DLSS: a feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
        RELEASED.fetch_add(1, Relaxed);
    }
}

/// A context the title made.
struct Context {
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    feature: Mutex<Option<Arc<Feature>>>,
    /// What the last feature that could not be made was asked for (render
    /// and output size, auto exposure): not tried again as long as the
    /// title asks the same.
    refused: Mutex<Option<([u32; 2], [u32; 2], bool)>>,
    /// Made for FSR: the runtime's side ([`crate::fsr`]); none, for DLSS.
    fsr: Option<crate::fsr::Context>,
    /// FAVELA: made for XeSS: Intel's runtime's side ([`crate::xess`]).
    xess: Option<crate::xess::Context>,
    history: History,
    /// FAVELA: Ray Reconstruction's feature ([`ray_reconstruct`]), apart
    /// from Super Resolution's: none until it is asked for and a frame has
    /// its guides.
    rr: Mutex<RrSlot>,
    /// Whether [`Context::rr`] ever held a feature: what a dispatch with
    /// Ray Reconstruction off reads in place of taking its lock.
    rr_made: AtomicBool,
    /// Dispatches Ray Reconstruction was wanted for, and the last picture it
    /// made (`LARP_RR_HOLD_FRAMES`).
    rr_last: Mutex<(u64, Option<RrPicture>)>,
    /// FAVELA: DLSS 5's neural rendering feature ([`neural_render`]),
    /// apart from Super Resolution's: none until `LARP_DLSS5` asks
    /// for its evaluation and a frame has been upscaled.
    #[cfg(feature = "dlss5-experimento")]
    nr: Mutex<Option<Arc<Feature>>>,
    /// FAVELA (16/12): a frame NGX could not evaluate (or whose feature
    /// could not be made) was recovered ([`recover`]): the next evaluation
    /// drops the history. Set at the failure, taken at the next dispatch.
    restart: AtomicBool,
}

/// `LARP_RR_HOLD_FRAMES` (0: never; 60 at most): the dispatches in a row a
/// short miss of Ray Reconstruction may leave its last picture for, where
/// Super Resolution's feature is not on the card ([`RrPicture::can_hold`]).
/// From skuza-oss/vodka 8ba2f2c (#4202 by ryacos; GPL-3.0). Read once.
fn rr_hold_frames() -> u64 {
    static FRAMES: OnceLock<u64> = OnceLock::new();
    *FRAMES.get_or_init(|| {
        let frames = std::env::var("LARP_RR_HOLD_FRAMES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(0).min(60);
        if frames > 0 {
            tracing::info!(
                target: "larp_gpu::host",
                "Ray Reconstruction: a miss of at most two presents keeps its last picture where Super Resolution is not \
                 on the card (LARP_RR_HOLD_FRAMES={frames})"
            );
        }
        frames
    })
}

/// The last picture Ray Reconstruction made: at which of its dispatches,
/// after how many presents, and into which output.
#[derive(Clone, Copy)]
struct RrPicture {
    dispatch: u64,
    presents: u64,
    output: usize,
}

impl RrPicture {
    /// Whether the output may keep it at dispatch `dispatch`, `hold` at most
    /// after it. A load can present hundreds of frames with no dispatch: two
    /// presents are the most either way. Never at a camera cut (`cut`; ours
    /// over vodka's: it is the last shot's), never where Super Resolution's
    /// feature is there to take the frame.
    fn can_hold(self, hold: u64, (dispatch, presents): (u64, u64), output: usize, cut: bool, sr_resident: bool) -> bool {
        !cut
            && !sr_resident
            && output == self.output
            && dispatch.checked_sub(self.dispatch).is_some_and(|gap| (1..=hold).contains(&gap))
            && presents.checked_sub(self.presents).is_some_and(|gap| gap <= 2)
    }
}

/// FAVELA: what a Ray Reconstruction feature is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RrRequest {
    /// The most it renders at.
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    /// The roughness in the normals' alpha (else a texture apart).
    packed: bool,
}

/// FAVELA: a context's Ray Reconstruction feature. (No memo of a refused
/// request, unlike Super Resolution's slot: a refusal pauses Ray
/// Reconstruction for `crate::rr::COOL_FRAMES` frames, so the request is
/// tried again once, for real, after the pause; the second refusal in a row
/// ends it for the run, `crate::rr::creation_failed`.)
#[derive(Default)]
struct RrSlot {
    feature: Option<Arc<Feature>>,
}

/// What [`ray_reconstruct`] does about its feature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RrStep {
    /// The feature held fits.
    Use,
    /// None fits: the one held goes and one is made.
    Make,
}

/// Whether a feature made for `made` serves `asked` at render size
/// `render`: the same output and roughness coding, a render size within
/// its own, and finding the exposure itself where that is asked.
fn rr_fits(made: &RrRequest, asked: &RrRequest, render: [u32; 2]) -> bool {
    made.output == asked.output
        && made.packed == asked.packed
        && render[0] <= made.render[0]
        && render[1] <= made.render[1]
        && (made.auto_exposure || !asked.auto_exposure)
}

fn rr_step(made: Option<&RrRequest>, asked: &RrRequest, render: [u32; 2]) -> RrStep {
    if made.is_some_and(|made| rr_fits(made, asked, render)) { RrStep::Use } else { RrStep::Make }
}

/// The hints a feature's preset is set by, one for each mode: Ray
/// Reconstruction's (`nvsdk_ngx_defs_dlssd.h`) or Super Resolution's.
fn preset_hints(ray_reconstruction: bool) -> [&'static std::ffi::CStr; 6] {
    if ray_reconstruction {
        [
            c"RayReconstruction.Hint.Render.Preset.DLAA",
            c"RayReconstruction.Hint.Render.Preset.Quality",
            c"RayReconstruction.Hint.Render.Preset.Balanced",
            c"RayReconstruction.Hint.Render.Preset.Performance",
            c"RayReconstruction.Hint.Render.Preset.UltraPerformance",
            c"RayReconstruction.Hint.Render.Preset.UltraQuality",
        ]
    } else {
        [
            c"DLSS.Hint.Render.Preset.DLAA",
            c"DLSS.Hint.Render.Preset.Quality",
            c"DLSS.Hint.Render.Preset.Balanced",
            c"DLSS.Hint.Render.Preset.Performance",
            c"DLSS.Hint.Render.Preset.UltraPerformance",
            c"DLSS.Hint.Render.Preset.UltraQuality",
        ]
    }
}

/// What a Ray Reconstruction feature is made with beyond Super
/// Resolution's parameters (`nvsdk_ngx_defs_dlssd.h`): the unified
/// denoiser and upscaler (`NVSDK_NGX_DLSS_Denoise_Mode_DLUnified`, 1), the
/// roughness packed in the normals' alpha or apart
/// (`NVSDK_NGX_DLSS_Roughness_Mode`), and hardware depth
/// (`NVSDK_NGX_DLSS_Depth_Type_HW`, 1: the title's depth buffer).
fn rr_create_parameters(packed: bool) -> [(&'static std::ffi::CStr, i32); 3] {
    [(c"DLSS.Denoise.Mode", 1), (c"DLSS.Roughness.Mode", i32::from(packed)), (c"DLSS.Use.HW.Depth", 1)]
}

/// The view-to-clip matrix Ray Reconstruction is given, from the dispatch's
/// camera (near and far in either order, the vertical field of view in
/// radians) in the row-vector convention; none where those are no camera.
/// From skuza-oss/vodka 779af6e4 (larpcity/larp PR #930).
fn view_to_clip(planes: [f32; 2], fov: f32, aspect: f32, depth_inverted: bool) -> Option<[[f32; 4]; 4]> {
    let near = planes[0].min(planes[1]);
    let far = planes[0].max(planes[1]);
    if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
        return None;
    }
    let sx = 1.0 / ((fov / 2.0).tan() * aspect);
    let sy = 1.0 / (fov / 2.0).tan();
    let (a, b) = if depth_inverted {
        (near / (far - near), near * far / (far - near))
    } else {
        (far / (near - far), near * far / (near - far))
    };
    Some([[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]])
}

/// What is known of the age of DLSS's history in a context.
///
/// The title says when it is to be dropped (the dispatch's reset), but a
/// dispatch that evaluates nothing took that with it, and frames in which
/// the title upscales nothing (a menu, a load) are no reset to it: the
/// history is then of another moment, and what moves draws a trail. So a
/// reset is owed until an evaluation has had it, and the first evaluation
/// more than two frames after the last one is a reset
/// (`LARP_DLSS_RESET_GAP=0`: only the title's own, at its own dispatch).
///
/// From this project's old engine (dc0fa8b4, f65d52ad), which has the gap
/// from VIctory-RTX a6ca26ef (HUAXIANs), there ported from MiniVI 158fba11.
#[derive(Default)]
struct History {
    /// The frame of the last evaluation; 0: none.
    last: AtomicU64,
    /// The title asked a reset no evaluation has had.
    owed: AtomicBool,
}

impl History {
    /// Whether the dispatch of frame `frame` drops the history; `asked`: the
    /// title's word.
    fn drops(&self, frame: u64, asked: bool) -> bool {
        if asked {
            self.owed.store(true, Relaxed);
        }
        let last = self.last.load(Relaxed);
        self.owed.load(Relaxed) || last != 0 && frame.saturating_sub(last) > 2
    }

    /// The dispatch of frame `frame` was evaluated. (Frame 0 counts as 1.)
    fn evaluated(&self, frame: u64) {
        self.owed.store(false, Relaxed);
        self.last.store(frame.max(1), Relaxed);
    }
}

fn reset_after_gap() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_DLSS_RESET_GAP").map_or(true, |v| v.trim() != "0"))
}

/// Since the start: features made and released, the detour's answers that
/// were not the title's.
static CREATED: AtomicU64 = AtomicU64::new(0);
static RELEASED: AtomicU64 = AtomicU64::new(0);
static FORCED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: evaluations, failed evaluations or creations,
/// resets asked, dispatches with nothing recorded (no host list or
/// resource), dispatches without an exposure texture, queries by type
/// (phase count, jitter, memory, other), and descriptions not known.
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);
static NO_EXPOSURE: AtomicU64 = AtomicU64::new(0);
static QUERIES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The last dispatch's render and output size.
static SIZES: [AtomicU32; 4] = [const { AtomicU32::new(0) }; 4];
/// The jitter passed since the last report: x and y, least and most.
static JITTER: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// Diagnostics: the pre-exposure passed since the last report, least and
/// most, and how many were not finite.
#[cfg(feature = "diagnostics")]
static PRE_EXPOSURE: Mutex<Option<([f32; 2], u64)>> = Mutex::new(None);

/// Diagnostics: what a dispatch asks, as far as it stays the same from
/// frame to frame: the five resources (colour, depth, motion vectors,
/// exposure, output), the render and output sizes, a reset, and whether
/// the pre-exposure and the frame's time are finite and above 0.
#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Asked {
    resources: [usize; 5],
    sizes: [u32; 4],
    reset: bool,
    sound: [bool; 2],
}

/// Diagnostics: a line at each dispatch that asks something other than the
/// one before it ([`Asked`]), the first 200: the log then has the frame at
/// which the title changed a resource, asked a reset or passed a value no
/// evaluation can use (a picture that goes black and stays so after a
/// change of scene is one of these, or is not the upscaler's).
#[cfg(feature = "diagnostics")]
fn asked(now: Asked, pre_exposure: f32, frame_ms: f32) {
    static LAST: Mutex<Option<Asked>> = Mutex::new(None);
    static SAID: AtomicU64 = AtomicU64::new(0);
    {
        let mut p = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner());
        let p = p.get_or_insert(([f32::MAX, f32::MIN], 0));
        if pre_exposure.is_finite() {
            p.0 = [p.0[0].min(pre_exposure), p.0[1].max(pre_exposure)];
        } else {
            p.1 += 1;
        }
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(now) {
        return;
    }
    let first = last.is_none();
    *last = Some(now);
    drop(last);
    if first || SAID.fetch_add(1, Relaxed) >= 200 {
        return;
    }
    let [colour, depth, vectors, exposure, output] = now.resources;
    tracing::debug!(
        frame = crate::frame::current(),
        colour = format_args!("{colour:#x}"),
        depth = format_args!("{depth:#x}"),
        motion_vectors = format_args!("{vectors:#x}"),
        exposure = format_args!("{exposure:#x}"),
        output = format_args!("{output:#x}"),
        render = format_args!("{}x{}", now.sizes[0], now.sizes[1]),
        upscale = format_args!("{}x{}", now.sizes[2], now.sizes[3]),
        reset = now.reset,
        pre_exposure,
        frame_ms,
        "upscaler: a dispatch asks other than the one before it"
    );
}

fn header_type(desc: *const u8) -> u64 {
    // SAFETY: the title passes a description, its type first.
    unsafe { desc.cast::<u64>().read_unaligned() }
}

fn read<T: Copy>(desc: *const u8, offset: usize) -> T {
    // SAFETY: a field of the description the title passed, by the layout
    // of `ffx_upscale.h`.
    unsafe { desc.add(offset).cast::<T>().read_unaligned() }
}

/// `ffxCreateContext(context, description, allocator)`: a context for the
/// upscaler taken ([`upscaler_of`]), fixed for its life; with the title's
/// own taken (the title took the FidelityFX path itself), for the default.
/// A context is written whatever the runtime answered: the title does not
/// test the result (`gctx_ffx_fsr_create_context_q`).
pub extern "system" fn create_context(context: *mut *mut c_void, desc: *const u8, _alloc: *const c_void) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: create context");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != CREATE_UPSCALE {
        once_unknown("create", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    let mut upscaler = match upscaler_of(taken()) {
        OWN => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
        u => u,
    };
    // FAVELA: XeSS's context; where the runtime refuses it, XeSS gives up and
    // the context is made for the upscaler asked before it (the next frame
    // reset takes that up for good, [`asked_upscaler`]).
    let mut xess = None;
    if upscaler == XESS {
        match crate::xess::create(desc) {
            Ok(made) => xess = Some(made),
            Err(why) => {
                crate::xess::give_up(&why);
                missing(XESS, &why);
                upscaler = match fallback_for_xess(PREVIOUS.load(Relaxed), ready, default_upscaler()) {
                    OWN => [DLSS, FSR].into_iter().find(|&u| ready(u)).unwrap_or(DLSS),
                    u => u,
                };
                tracing::warn!(
                    target: "larp_gpu::host",
                    why,
                    instead = name(upscaler),
                    "upscaler: XeSS refused the title's context; made for the upscaler asked before it"
                );
            }
        }
    }
    let (fsr, code) = match upscaler {
        FSR => {
            let (fsr, code) = crate::fsr::create(desc);
            (Some(fsr), code)
        }
        _ => (None, FFX_OK),
    };
    let ctx = Context {
        flags: read(desc, 0x10),
        max_render: [read(desc, 0x14), read(desc, 0x18)],
        max_upscale: [read(desc, 0x1C), read(desc, 0x20)],
        feature: Mutex::new(None),
        refused: Mutex::new(None),
        fsr,
        xess,
        history: History::default(),
        rr: Mutex::new(RrSlot::default()),
        rr_made: AtomicBool::new(false),
        rr_last: Mutex::new((0, None)),
        #[cfg(feature = "dlss5-experimento")]
        nr: Mutex::new(None),
        restart: AtomicBool::new(false),
    };
    CONTEXT_LINES.store(ctx.max_render[1], Relaxed);
    tracing::info!(
        upscaler = name(upscaler),
        flags = format_args!("{:#x}", ctx.flags),
        hdr = ctx.flags & FFX_HDR != 0,
        depth_inverted = ctx.flags & FFX_DEPTH_INVERTED != 0,
        auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0,
        max_render = format_args!("{}x{}", ctx.max_render[0], ctx.max_render[1]),
        max_upscale = format_args!("{}x{}", ctx.max_upscale[0], ctx.max_upscale[1]),
        "upscaler: the title made its FidelityFX context"
    );
    // SAFETY: the title's slot for the context.
    unsafe { context.write(Box::into_raw(Box::new(ctx)).cast()) };
    code
}

/// `ffxDestroyContext(context, allocator)`.
pub extern "system" fn destroy_context(context: *mut *mut c_void, _alloc: *const c_void) -> u32 {
    if context.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`; the title destroys it once.
    drop(unsafe { Box::from_raw(ctx.cast::<Context>()) });
    // SAFETY: the title's slot.
    unsafe { context.write(std::ptr::null_mut()) };
    tracing::debug!("upscaler: the title destroyed its FidelityFX context");
    FFX_OK
}

/// FSR's Halton number (`ffx_fsr3upscaler.cpp` `halton`).
fn halton(index: i32, base: i32) -> f32 {
    let (mut f, mut result) = (1.0f32, 0.0f32);
    let mut current = index;
    while current > 0 {
        f /= base as f32;
        result += f * (current % base) as f32;
        current = (current as f32 / base as f32).floor() as i32;
    }
    result
}

/// `ffxQuery(context, description)`: on an FSR context the runtime's
/// answer ([`crate::fsr::query`]), else answered here.
pub extern "system" fn query(context: *mut *mut c_void, desc: *mut u8) -> u32 {
    if desc.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = if context.is_null() { std::ptr::null_mut() } else { unsafe { context.read() } };
    if !ctx.is_null() {
        // SAFETY: made by `create_context`, alive until the title destroys
        // it.
        let ctx = unsafe { &*ctx.cast::<Context>() };
        if let Some(fsr) = &ctx.fsr
            && let Some(code) = crate::fsr::query(fsr, desc)
        {
            let i = match header_type(desc) {
                QUERY_PHASE_COUNT => 0,
                QUERY_JITTER_OFFSET => 1,
                _ => 2,
            };
            QUERIES[i].fetch_add(1, Relaxed);
            return code;
        }
    }
    let desc = desc.cast_const();
    match header_type(desc) {
        QUERY_PHASE_COUNT => {
            QUERIES[0].fetch_add(1, Relaxed);
            let render: u32 = read(desc, 0x10);
            let display: u32 = read(desc, 0x14);
            let out: *mut i32 = read(desc, 0x18);
            if render == 0 || out.is_null() {
                return FFX_PARAMETER;
            }
            // As FSR: 8 times the ratio of pixel areas.
            let count = (8.0f32 * (display as f32 / render as f32).powf(2.0)) as i32;
            // SAFETY: the title's out pointer.
            unsafe { out.write(count) };
            FFX_OK
        }
        QUERY_JITTER_OFFSET => {
            QUERIES[1].fetch_add(1, Relaxed);
            let index: i32 = read(desc, 0x10);
            let count: i32 = read(desc, 0x14);
            let (x, y): (*mut f32, *mut f32) = (read(desc, 0x18), read(desc, 0x20));
            if count <= 0 || x.is_null() || y.is_null() {
                return FFX_PARAMETER;
            }
            let i = index.rem_euclid(count) + 1;
            // SAFETY: the title's out pointers.
            unsafe {
                x.write(halton(i, 2) - 0.5);
                y.write(halton(i, 3) - 0.5);
            }
            FFX_OK
        }
        QUERY_GPU_MEMORY => {
            QUERIES[2].fetch_add(1, Relaxed);
            let out: *mut u64 = read(desc, 0x10);
            if out.is_null() {
                return FFX_PARAMETER;
            }
            // SAFETY: `FfxApiEffectMemoryUsage`: total, aliasable.
            unsafe {
                out.write_unaligned(0);
                out.add(1).write_unaligned(0);
            }
            FFX_OK
        }
        other => {
            QUERIES[3].fetch_add(1, Relaxed);
            once_unknown("query", other);
            FFX_UNKNOWN_DESCTYPE
        }
    }
}

fn once_unknown(call: &str, kind: u64) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(call, kind = format_args!("{kind:#x}"), "DLSS: a FidelityFX description of a kind not answered (said once)");
    }
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result = format_args!("{result:#x}"),
            "DLSS: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

// FAVELA (16/12): two corrections of fidelity ported from Kelvaroq
// 0.3.1-test.46, the Kelvaroq contributors, GPL-3.0-or-later
// (`presentation/upscale/recovery.rs` and `recovery/`, `dlss/mask.rs`):
// a frame NGX could not evaluate writes the native colour upscaled by
// bilinear and the next one drops the history ([`recover`],
// `LARP_DLSS_RECOVERY`); the title's reactive mask reaches NGX only where
// NGX can read it ([`checked_mask`], `LARP_DLSS_MASK_CHECK`).

/// Since the start: failed frames written by the bilinear pass, reactive
/// masks not given to NGX, masks taken out of unordered access for NGX.
static RECOVERED: AtomicU64 = AtomicU64::new(0);
static MASK_REFUSED: AtomicU64 = AtomicU64::new(0);
static MASK_MOVED: AtomicU64 = AtomicU64::new(0);

/// A switch on by default: off for `0`, `off`, `false` or `no` (any case,
/// about spaces); on for anything else, and where the variable is not set.
fn switch_on(value: Option<&str>) -> bool {
    // (off by default until the image proof; on for `1`, `on`, `true`, `yes`: owner's rule, 16/12)
    value.map(str::trim).is_some_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.eq_ignore_ascii_case(on)))
}

/// `LARP_DLSS_RECOVERY`: a failed frame recovered ([`recover`]); off by
/// default until its image proof. Read once.
fn recovery_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LARP_DLSS_RECOVERY").ok().as_deref()))
}

/// Where the title's upscaler description names its mask of transparency and
/// composition: the resource after the reactive mask (0xD8).
const TRANSPARENCY_MASK: usize = 0xD8 + std::mem::size_of::<crate::ffx::Resource>();
const _: () = assert!(TRANSPARENCY_MASK == 0x108);

/// `LARP_DLSS_MASK_CHECK`: the title's reactive mask checked before NGX
/// reads it ([`checked_mask`]); off by default until its image proof. Read once.
fn mask_check_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| switch_on(std::env::var("LARP_DLSS_MASK_CHECK").ok().as_deref()))
}

/// A frame NGX could not evaluate, or whose feature could not be made
/// (`cause`): with `LARP_DLSS_RECOVERY` on, the next evaluation drops the
/// history ([`Context::restart`]), and the native colour of `e`, upscaled
/// by bilinear to `upscale`, is written into the output in its place
/// (`recovery`; given up for the run at its first failure, which leaves
/// the output as it was). Kelvaroq's `Recovery::dispatch` and `native`.
fn recover(
    ctx: &Context,
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    e: &Evaluated,
    upscale: [u32; 2],
    cause: &'static str,
) {
    if !recovery_on() {
        return;
    }
    ctx.restart.store(true, Relaxed);
    if !recovery::record(list, state, e.color, e.out, e.render, upscale) {
        return;
    }
    RECOVERED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::warn!(
            cause,
            render = format_args!("{}x{}", e.render[0], e.render[1]),
            upscale = format_args!("{}x{}", upscale[0], upscale[1]),
            "DLSS: evaluation failed; the native colour, upscaled by bilinear, written in its place, and the next \
             frame resets (LARP_DLSS_RECOVERY)"
        );
    }
}

/// Why the title's reactive mask is not given to NGX ([`mask_fits`],
/// [`mask_access`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskRefusal {
    /// Smaller than the render size (or a render size of nothing).
    Size,
    /// A format NGX does not read as a colour mask.
    Format,
    /// No plain 2D texture shaders may read: another dimension, mips,
    /// slices, samples, or shader views denied.
    Dimension,
    /// In a layout NGX cannot read it in, and not unordered access.
    Layout,
}

impl MaskRefusal {
    fn why(self) -> &'static str {
        match self {
            MaskRefusal::Size => "size (smaller than the render size)",
            MaskRefusal::Format => "format",
            MaskRefusal::Dimension => "dimension (no plain readable 2D texture: mips, slices, samples or no shader views)",
            MaskRefusal::Layout => "layout (neither readable by shaders nor unordered access)",
        }
    }
}

/// The formats taken for a reactive mask: colour formats a shader reads as
/// floats (no typeless, integer, depth, compressed or video formats).
fn mask_format_ok(format: DXGI_FORMAT) -> bool {
    // FAVELA (kelvaroq 16/12): a list of what is REFUSED, so that a mask the title gives today in any
    // colour format (typeless ones included: NGX makes its own view) still reaches NGX as before;
    // only what NGX cannot read as a mask is left out: no format, depth and stencil, integers,
    // block-compressed and video formats.
    use windows::Win32::Graphics::Dxgi::Common::*;
    let refused = matches!(
        format,
        DXGI_FORMAT_UNKNOWN
            // depth and stencil (their typeless and typed views)
            | DXGI_FORMAT_R32G8X24_TYPELESS
            | DXGI_FORMAT_D32_FLOAT_S8X24_UINT
            | DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS
            | DXGI_FORMAT_X32_TYPELESS_G8X24_UINT
            | DXGI_FORMAT_D32_FLOAT
            | DXGI_FORMAT_R24G8_TYPELESS
            | DXGI_FORMAT_D24_UNORM_S8_UINT
            | DXGI_FORMAT_R24_UNORM_X8_TYPELESS
            | DXGI_FORMAT_X24_TYPELESS_G8_UINT
            | DXGI_FORMAT_D16_UNORM
            // integers, read as integers, not as a weight
            | DXGI_FORMAT_R32G32B32A32_UINT
            | DXGI_FORMAT_R32G32B32A32_SINT
            | DXGI_FORMAT_R32G32B32_UINT
            | DXGI_FORMAT_R32G32B32_SINT
            | DXGI_FORMAT_R16G16B16A16_UINT
            | DXGI_FORMAT_R16G16B16A16_SINT
            | DXGI_FORMAT_R32G32_UINT
            | DXGI_FORMAT_R32G32_SINT
            | DXGI_FORMAT_R10G10B10A2_UINT
            | DXGI_FORMAT_R8G8B8A8_UINT
            | DXGI_FORMAT_R8G8B8A8_SINT
            | DXGI_FORMAT_R16G16_UINT
            | DXGI_FORMAT_R16G16_SINT
            | DXGI_FORMAT_R32_UINT
            | DXGI_FORMAT_R32_SINT
            | DXGI_FORMAT_R8G8_UINT
            | DXGI_FORMAT_R8G8_SINT
            | DXGI_FORMAT_R16_UINT
            | DXGI_FORMAT_R16_SINT
            | DXGI_FORMAT_R8_UINT
            | DXGI_FORMAT_R8_SINT
    );
    // block-compressed (BC1..BC7) and video formats
    let compressed = (70..=99).contains(&format.0);
    let video = format.0 >= 100;
    !(refused || compressed || video)
}

/// The title's reactive mask, by its host texture's description, against
/// what NGX reads at render size `render` (Kelvaroq's `dlss/mask.rs`
/// `access`, its checks of the texture; the format is ours).
fn mask_fits(desc: &D3D12_RESOURCE_DESC, render: [u32; 2]) -> Result<(), MaskRefusal> {
    if desc.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
        || desc.MipLevels != 1
        || desc.DepthOrArraySize != 1
        || desc.SampleDesc.Count != 1
        || desc.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 != 0
    {
        return Err(MaskRefusal::Dimension);
    }
    if render.contains(&0) || desc.Width < u64::from(render[0]) || desc.Height < render[1] {
        return Err(MaskRefusal::Size);
    }
    if !mask_format_ok(desc.Format) {
        return Err(MaskRefusal::Format);
    }
    Ok(())
}

/// What NGX's read of the mask needs, by the layout it stands in here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MaskAccess {
    /// Readable as it stands (or an alias view's copy, ours and readable).
    Read,
    /// In unordered access: taken to the shader resource layout around the
    /// evaluation and back (Kelvaroq's `Transition`).
    Transition,
    /// In a layout shaders cannot read.
    Omit,
    /// Not known here: given as before.
    Unknown,
}

/// Kelvaroq's `access`, by the layout (`D3D12_BARRIER_LAYOUT`) the mask's
/// single subresource stands in where the evaluation is recorded.
fn mask_access(layout: Option<u32>, alias: bool) -> MaskAccess {
    use crate::barriers::{LAYOUT_COMMON, LAYOUT_SHADER_RESOURCE, LAYOUT_UNORDERED_ACCESS};
    // GENERIC_READ 1; the direct queue's COMMON 18, GENERIC_READ 19,
    // SHADER_RESOURCE 21; the compute queue's 24, 25, 27.
    const READABLE: [u32; 9] = [LAYOUT_COMMON, 1, LAYOUT_SHADER_RESOURCE, 18, 19, 21, 24, 25, 27];
    // The direct queue's UNORDERED_ACCESS 20, the compute queue's 26.
    const UNORDERED: [u32; 3] = [LAYOUT_UNORDERED_ACCESS, 20, 26];
    if alias {
        return MaskAccess::Read;
    }
    match layout {
        None => MaskAccess::Unknown,
        Some(l) if READABLE.contains(&l) => MaskAccess::Read,
        Some(l) if UNORDERED.contains(&l) => MaskAccess::Transition,
        Some(_) => MaskAccess::Omit,
    }
}

/// The layout the single subresource of the title's mask `title` (host
/// texture `texture`) stands in where `list` stands: as the list's own
/// entries left it, else as the lists submitted so far did (Kelvaroq's
/// `layout_here`); none where that is not one layout or not known.
fn mask_layout(list: &crate::host::HostList, title: This, texture: &ID3D12Resource) -> Option<u32> {
    let copy = crate::resource::host_copy_made(title)?;
    if copy.texture.as_raw() != texture.as_raw() {
        return None;
    }
    let one = |layouts: Vec<([u32; 6], u32)>| {
        let first = layouts.first()?.1;
        layouts.iter().all(|&(_, l)| l == first).then_some(first)
    };
    match list.layouts_for_read_copy(&copy) {
        Some(here) => one(here),
        None => one(copy.layouts()),
    }
}

/// The reactive mask as it is given to NGX ([`checked_mask`]), and the
/// barrier that takes it back to unordered access, recorded when this goes
/// (after the evaluation that read it).
struct CheckedMask<'a> {
    resource: Option<*mut c_void>,
    list: &'a crate::host::HostList,
    back: Option<crate::barriers::Texture>,
}

impl Drop for CheckedMask<'_> {
    fn drop(&mut self) {
        if let Some(back) = self.back.take() {
            crate::barriers::record_textures(&self.list.list, &[back]);
        }
    }
}

/// The title's reactive mask (`title`; its host texture `given`, from
/// [`input`]) checked for NGX's read at render size `render`, where `check`
/// (`LARP_DLSS_MASK_CHECK`) asks it: one that does not fit ([`mask_fits`]) or
/// stands in a layout shaders cannot read is not given, as if the title gave
/// none (counted, said once for each reason); one in unordered access is
/// taken to the shader resource layout until the returned value goes. A mask
/// that fits and is readable is given as before, with nothing recorded.
fn checked_mask<'a>(
    list: &'a crate::host::HostList,
    title: This,
    given: Option<*mut c_void>,
    render: [u32; 2],
    check: bool,
) -> CheckedMask<'a> {
    let mut mask = CheckedMask { resource: given, list, back: None };
    let Some(raw) = given else { return mask };
    if !check {
        return mask;
    }
    // SAFETY: the mask's host texture, alive while the title's resource is,
    // through this call.
    let Some(texture) = (unsafe { ID3D12Resource::from_raw_borrowed(&raw) }) else { return mask };
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    let refused = match mask_fits(&desc, render) {
        Err(why) => Some(why),
        Ok(()) => {
            let layout = mask_layout(list, title, texture);
            match (mask_access(layout, crate::resource::alias_of(title).is_some()), layout) {
                (MaskAccess::Transition, Some(layout)) => {
                    let [there, back] = crate::barriers::around(
                        texture,
                        crate::barriers::WHOLE,
                        layout,
                        crate::barriers::ACCESS_SHADER_RESOURCE,
                    );
                    crate::barriers::record_textures(&list.list, &[there]);
                    mask.back = Some(back);
                    if MASK_MOVED.fetch_add(1, Relaxed) == 0 {
                        tracing::info!(
                            layout,
                            "DLSS: the title's reactive mask stands in unordered access; taken to the shader resource \
                             layout around Ray Reconstruction's read and back (LARP_DLSS_MASK_CHECK; said once; counted)"
                        );
                    }
                    None
                }
                (MaskAccess::Omit, _) => Some(MaskRefusal::Layout),
                _ => None,
            }
        }
    };
    if let Some(why) = refused {
        mask.resource = None;
        MASK_REFUSED.fetch_add(1, Relaxed);
        static SAID: [AtomicBool; 4] = [const { AtomicBool::new(false) }; 4];
        if !SAID[why as usize].swap(true, Relaxed) {
            tracing::warn!(
                reason = why.why(),
                size = format_args!("{}x{}", desc.Width, desc.Height),
                render = format_args!("{}x{}", render[0], render[1]),
                format = desc.Format.0,
                dimension = desc.Dimension.0,
                mips = desc.MipLevels,
                slices = desc.DepthOrArraySize,
                samples = desc.SampleDesc.Count,
                flags = format_args!("{:#x}", desc.Flags.0),
                "DLSS: the title's reactive mask is not given to NGX, as if the title gave none \
                 (LARP_DLSS_MASK_CHECK; said once for each reason; counted)"
            );
        }
    }
    mask
}

/// The perf-quality value for a render-to-output ratio. A size on the
/// title's grid ([`GRID`]) lies a little to either side of its mode's
/// ratio.
fn perf_quality(ratio: f32) -> i32 {
    match ratio {
        r if r >= NATIVE => 5, // DLAA
        r if r >= 0.65 => 2,  // MaxQuality (0.667)
        r if r >= 0.57 => 1,  // Balanced (0.58)
        r if r >= 0.49 => 0,  // MaxPerf (0.5)
        _ => 3,               // UltraPerformance (0.333)
    }
}

/// Makes a feature on `list` for a render size up to `render` and an output
/// of `output`.
fn make_feature(
    ngx: &Ngx,
    ctx: &Context,
    list: *mut c_void,
    render: [u32; 2],
    output: [u32; 2],
    auto_exposure: bool,
    // FAVELA: `Some`: a Ray Reconstruction feature ([`Feature::packed`]).
    packed: Option<bool>,
) -> Option<Feature> {
    let _zone = larp_tracy::zone!("upscaler: make the feature");
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        once_failed("allocating a parameter map", result);
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    let quality = perf_quality(render[0] as f32 / output[0].max(1) as f32);
    let mut flags = 0;
    if ctx.flags & FFX_HDR != 0 {
        flags |= DLSS_IS_HDR;
    }
    if ctx.flags & FFX_DISPLAY_RESOLUTION_MV == 0 {
        flags |= DLSS_MV_LOW_RES;
    }
    if ctx.flags & FFX_MV_JITTERED != 0 {
        flags |= DLSS_MV_JITTERED;
    }
    if ctx.flags & FFX_DEPTH_INVERTED != 0 {
        flags |= DLSS_DEPTH_INVERTED;
    }
    if auto_exposure {
        flags |= DLSS_AUTO_EXPOSURE;
    }
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", render[0]);
    map.set_u32(c"Height", render[1]);
    map.set_u32(c"OutWidth", output[0]);
    map.set_u32(c"OutHeight", output[1]);
    map.set_i32(c"PerfQualityValue", quality);
    map.set_i32(c"DLSS.Feature.Create.Flags", flags);
    map.set_i32(c"DLSS.Enable.Output.Subrects", 0);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    // FAVELA: Ray Reconstruction's own parameters, its preset and its
    // feature in Super Resolution's place (`crate::rr`).
    let preset = match packed {
        Some(packed) => {
            for (name, value) in rr_create_parameters(packed) {
                map.set_i32(name, value);
            }
            crate::rr::preset()
        }
        None => ngx.preset,
    };
    for hint in preset_hints(packed.is_some()) {
        map.set_u32(hint, preset);
    }
    let feature_id = if packed.is_some() { NGX_FEATURE_RAY_RECONSTRUCTION } else { NGX_FEATURE_SUPER_SAMPLING };
    let mut handle = std::ptr::null_mut();
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory(if packed.is_some() {
        "right before the DLSS Ray Reconstruction feature is made"
    } else {
        "right before the DLSS feature is made"
    });
    if packed.is_none() {
        DRIVER_PRESET.store(RECOMMENDED, Relaxed);
    }
    // SAFETY: an open host list, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list, feature_id, params, &mut handle) };
    memory(if packed.is_some() {
        "right after the DLSS Ray Reconstruction feature is made"
    } else {
        "right after the DLSS feature is made"
    });
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        once_failed(if packed.is_some() { "creating the Ray Reconstruction feature" } else { "creating the feature" }, result);
        return None;
    }
    CREATED.fetch_add(1, Relaxed);
    if let Some(packed) = packed {
        static LOADED_SAID: AtomicBool = AtomicBool::new(false);
        crate::ngxfiles::say_loaded("nvngx_dlssd.dll", &LOADED_SAID);
        tracing::info!(
            target: "larp_gpu::host",
            render = format_args!("{}x{}", render[0], render[1]),
            output = format_args!("{}x{}", output[0], output[1]),
            perf_quality = quality,
            preset = preset_name(preset),
            flags = format_args!("{flags:#x}"),
            packed_roughness = packed,
            "Ray Reconstruction: feature made (NVSDK_NGX_Feature_RayReconstruction, LARP_DLSS_RR)"
        );
        return Some(Feature { handle: handle as usize, params: params as usize, render, output, auto_exposure, packed: Some(packed) });
    }
    static LOADED_SAID: AtomicBool = AtomicBool::new(false);
    crate::ngxfiles::say_loaded("nvngx_dlss.dll", &LOADED_SAID);
    tracing::info!(
        render = format_args!("{}x{}", render[0], render[1]),
        output = format_args!("{}x{}", output[0], output[1]),
        perf_quality = quality,
        preset = match ngx.preset {
            RECOMMENDED => format!(
                "recommended by NVIDIA (the header's default for this mode: {})",
                preset_name(nvidia_default_for(quality))
            ),
            p => preset_name(p),
        },
        flags = format_args!("{flags:#x}"),
        "DLSS: feature made"
    );
    Some(Feature { handle: handle as usize, params: params as usize, render, output, auto_exposure, packed: None })
}

/// What a dispatch evaluates with, as Super Resolution and Ray
/// Reconstruction both take it.
struct Evaluated {
    color: *mut c_void,
    out: *mut c_void,
    depth: *mut c_void,
    vectors: *mut c_void,
    exposure: Option<*mut c_void>,
    jitter: [f32; 2],
    scale: [f32; 2],
    render: [u32; 2],
    frame_ms: f32,
    pre_exposure: f32,
}

/// The parameters of an evaluation that Super Resolution and Ray
/// Reconstruction share, set on the feature's map (under [`LOCK`]).
fn set_evaluation(map: &Map, e: &Evaluated, reset: bool) {
    map.set_resource(c"Color", e.color);
    map.set_resource(c"Output", e.out);
    map.set_resource(c"Depth", e.depth);
    map.set_resource(c"MotionVectors", e.vectors);
    map.set_resource(c"ExposureTexture", e.exposure.unwrap_or(std::ptr::null_mut()));
    // Androtim/MiniXS c7ae275 (PR #490), from larpcity/larp #1416: a NaN or an
    // infinity the title passes never reaches NGX (it would stay in the history).
    let safe_jitter = sanitize_jitter(e.jitter);
    let safe_scale = sanitize_mv_scale(e.scale);
    let (safe_pre_exposure, safe_frame_ms) = sanitize_scalars(e.pre_exposure, e.frame_ms);
    map.set_f32(c"Jitter.Offset.X", safe_jitter[0]);
    map.set_f32(c"Jitter.Offset.Y", safe_jitter[1]);
    map.set_f32(c"MV.Scale.X", safe_scale[0]);
    map.set_f32(c"MV.Scale.Y", safe_scale[1]);
    map.set_i32(c"Reset", i32::from(reset));
    map.set_f32(c"Sharpness", 0.0);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Width", e.render[0]);
    map.set_u32(c"DLSS.Render.Subrect.Dimensions.Height", e.render[1]);
    map.set_f32(c"DLSS.Pre.Exposure", safe_pre_exposure);
    map.set_f32(c"DLSS.Exposure.Scale", 1.0);
    map.set_f32(c"FrameTimeDeltaInMsec", safe_frame_ms);
}

/// What a Ray Reconstruction evaluation takes beyond [`Evaluated`].
struct Reconstructed {
    /// The most the feature renders at, and the output's size.
    wanted_render: [u32; 2],
    upscale: [u32; 2],
    auto_exposure: bool,
    /// The title's reactive mask, where it gives one.
    reactive: Option<*mut c_void>,
    /// Its transparency mask, to join to it ([`crate::rr::masks`]).
    transparency: Option<*mut c_void>,
    /// The title asks the history dropped (or it is owed, [`History`]).
    reset: bool,
    planes: [f32; 2],
    fov: f32,
}

/// FAVELA: DLSS Ray Reconstruction evaluated on `list` in Super Resolution's
/// place, where this frame has its guides ([`crate::rr::gather`]) and a
/// feature for them is there or can be made. `Some`: it ran, and whether
/// its history was reset; `None`: this frame is Super Resolution's (said by
/// `crate::rr`, once per reason).
///
/// Ported from skuza-oss/vodka `dlss.rs` (GPL-3.0; 779af6e4, 08aa0a43,
/// v0.7.0 ad61e457), the port of larpcity/larp PR #930 (wh1te-rgb,
/// Swaizhd), on this engine's own slot and history. Ours over vodka's, for
/// its issues #782, #1656 and #449: no feature is made without room on the
/// card ([`crate::rr::may_create`]); a feature that no longer fits (a
/// change of mode or output) goes, with Super Resolution's, before its
/// successor is made, so a switch holds one feature and not four; Super
/// Resolution's feature stays beside it only where the card has ample room
/// ([`crate::rr::keeps_sr`]); and every failure is Super Resolution's
/// frame, with a line.
fn ray_reconstruct(
    ngx: &Ngx,
    ctx: &Context,
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    e: &Evaluated,
    r: &Reconstructed,
) -> Option<bool> {
    // SAFETY: the colour's host texture, alive while the title's resource
    // is, through this call.
    let color = unsafe { ID3D12Resource::from_raw_borrowed(&e.color) };
    // SAFETY: as above, of the depth.
    let depth = unsafe { ID3D12Resource::from_raw_borrowed(&e.depth) };
    let guides = crate::rr::gather(list, e.render, ctx.flags, color, depth)?;
    if guides.converted {
        // The guides' pass left the list in a state of ours.
        state.after_foreign(list);
    }
    let reactive = r.reactive.or_else(|| guides.reactive.as_ref().map(Interface::as_raw));
    let joined = match (&reactive, &r.transparency) {
        // SAFETY: the host textures of the title's masks, or the guides'
        // own, alive through this call.
        (Some(given), Some(glass)) => unsafe {
            ID3D12Resource::from_raw_borrowed(given)
                .zip(ID3D12Resource::from_raw_borrowed(glass))
                .and_then(|(given, glass)| crate::rr::masks::join(list, given, glass, e.render))
        },
        _ => None,
    };
    if joined.is_some() {
        state.after_foreign(list);
    }
    let reactive = joined.as_ref().map(Interface::as_raw).or(reactive);
    let asked = RrRequest { render: r.wanted_render, output: r.upscale, auto_exposure: r.auto_exposure, packed: guides.packed };
    let raw = list.list.as_raw();
    let (feature, made_here) = {
        let mut slot = ctx.rr.lock().unwrap_or_else(|e| e.into_inner());
        let made = slot.feature.as_ref().map(|f| RrRequest {
            render: f.render,
            output: f.output,
            auto_exposure: f.auto_exposure,
            packed: f.packed.unwrap_or(false),
        });
        match rr_step(made.as_ref(), &asked, e.render) {
            RrStep::Use => (slot.feature.clone(), false),
            RrStep::Make => {
                // The feature of the old sizes goes first (the lists that
                // evaluated it hold it until they have run).
                drop(slot.feature.take());
                if !crate::rr::may_create() {
                    return None;
                }
                // And Super Resolution's, of the old sizes too: it is made
                // again by the first frame that needs it.
                let stale = ctx.feature.lock().unwrap_or_else(|e| e.into_inner()).take();
                drop(stale);
                let made = {
                    let _held = lock();
                    make_feature(ngx, ctx, raw, asked.render, asked.output, asked.auto_exposure, Some(asked.packed))
                };
                slot.feature = made.map(Arc::new);
                (slot.feature.clone(), true)
            }
        }
    };
    if made_here {
        // NGX's creation records into the list, failed or not.
        state.after_foreign(list);
        if feature.is_some() {
            ctx.rr_made.store(true, Relaxed);
            crate::rr::feature_made();
        }
    }
    let Some(feature) = feature else {
        crate::rr::creation_failed();
        return None;
    };
    crate::cardzones::own(list, "layer: upscaler (DLSS RR)");
    let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
    let world_to_view = guides.view.map(|v| v.world_to_view);
    let to_clip = view_to_clip(r.planes, r.fov, e.render[0] as f32 / e.render[1].max(1) as f32, ctx.flags & FFX_DEPTH_INVERTED != 0);
    // The other feature evaluated the last frame: this one's history is of
    // frames ago.
    let reset = r.reset || crate::rr::switching(true);
    let null = std::ptr::null_mut();
    let result = {
        let _held = lock();
        set_evaluation(&map, e, reset);
        map.set_resource(c"DLSS.Input.DiffuseAlbedo", guides.albedo.as_raw());
        map.set_resource(c"DLSS.Input.SpecularAlbedo", guides.specular.as_raw());
        map.set_resource(c"GBuffer.Normals", guides.normals.as_raw());
        map.set_resource(c"GBuffer.Roughness", guides.roughness.as_ref().map_or(null, Interface::as_raw));
        map.set_resource(c"DLSSD.SpecularHitDistance", guides.hit.as_ref().map_or(null, Interface::as_raw));
        map.set_resource(c"DLSS.Input.Bias.Current.Color.Mask", reactive.unwrap_or(null));
        map.set_resource(c"GBuffer.SpecularMvec", guides.specular_mv.as_ref().map_or(null, Interface::as_raw));
        // The matrices are read at the evaluation, below: they live to it.
        map.set_pointer(c"WorldToViewMatrix", world_to_view.as_ref().map_or(std::ptr::null(), |m| m.as_ptr().cast()));
        map.set_pointer(c"ViewToClipMatrix", to_clip.as_ref().map_or(std::ptr::null(), |m| m.as_ptr().cast()));
        // SAFETY: an open host list, a live feature and its map; the guides
        // are kept by the list until it has run.
        unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
    };
    // NGX left the list in a state of its own.
    state.after_foreign(list);
    // The list's run needs the feature: released only after it.
    list.hold(Box::new(feature));
    if !succeeded(result) {
        crate::rr::eval_failed(result);
        return None;
    }
    crate::rr::report_inputs(guides.inputs(e.render));
    crate::rr::took(true);
    crate::rr::eval_succeeded();
    // One feature on the card: Super Resolution's goes while this one runs,
    // unless the card has ample room for both.
    let idle = {
        let mut sr = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
        if sr.is_some() && !crate::rr::keeps_sr() { sr.take() } else { None }
    };
    drop(idle);
    Some(reset)
}


/// Makes a neural rendering feature on `list` for an output of
/// `output`, with the parameters the plugin's own backend sets at the
/// making: the output's size and its preset hint, under the generic
/// masks Super Resolution's making sets too. `None`: the core refused
/// (or no map could be had) -- [`crate::nr`] has ended it for the run
/// by the time this returns.
fn make_nr_feature(ngx: &Ngx, list: *mut c_void, output: [u32; 2]) -> Option<Feature> {
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        crate::nr::end(crate::nr::End::Refused(result));
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"DLSSNR.Width", output[0]);
    map.set_u32(c"DLSSNR.Height", output[1]);
    map.set_u32(c"DLSSNR.Hint.Render.Preset", crate::nr::knobs().preset);
    map.set_i32(c"FreeMemOnReleaseFeature", 1);
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open host list, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list, NGX_FEATURE_NEURAL_RENDERING, params, &mut handle) };
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        crate::nr::end(crate::nr::End::Refused(result));
        return None;
    }
    crate::nr::feature_made(output);
    Some(Feature { handle: handle as usize, params: params as usize, render: output, output, auto_exposure: false, packed: None })
}

/// The parameters of a neural rendering evaluation, the plugin's own
/// set (`DLSSNR.*`): the finished colour read and written in place
/// (the uplift's output may be its input's own resource), the frame's
/// depth and motion vectors with their subrects, and the strengths of
/// [`crate::nr::knobs`].
fn set_nr_evaluation(map: &Map, e: &Evaluated, output: [u32; 2], vectors: [u32; 2], depth_inverted: bool, reset: bool) {
    map.set_resource(c"DLSSNR.Color", e.out);
    map.set_resource(c"DLSSNR.Output", e.out);
    map.set_resource(c"DLSSNR.Depth", e.depth);
    map.set_resource(c"DLSSNR.MVec", e.vectors);
    map.set_u32(c"DLSSNR.Width", output[0]);
    map.set_u32(c"DLSSNR.Height", output[1]);
    map.set_u32(c"DLSSNR.ColorSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.ColorSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.ColorSubrectWidth", output[0]);
    map.set_u32(c"DLSSNR.ColorSubrectHeight", output[1]);
    map.set_u32(c"DLSSNR.OutputSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.OutputSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.OutputSubrectWidth", output[0]);
    map.set_u32(c"DLSSNR.OutputSubrectHeight", output[1]);
    map.set_u32(c"DLSSNR.DepthSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.DepthSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.DepthSubrectWidth", e.render[0]);
    map.set_u32(c"DLSSNR.DepthSubrectHeight", e.render[1]);
    map.set_u32(c"DLSSNR.MVecSubrectBaseX", 0);
    map.set_u32(c"DLSSNR.MVecSubrectBaseY", 0);
    map.set_u32(c"DLSSNR.MVecSubrectWidth", vectors[0]);
    map.set_u32(c"DLSSNR.MVecSubrectHeight", vectors[1]);
    let scale = sanitize_mv_scale(e.scale);
    map.set_f32(c"DLSSNR.MVecScaleX", scale[0]);
    map.set_f32(c"DLSSNR.MVecScaleY", scale[1]);
    map.set_u32(c"DLSSNR.DepthInverted", u32::from(depth_inverted));
    map.set_u32(c"DLSSNR.Reset", u32::from(reset));
    map.set_u32(c"DLSSNR.Hint.Render.Preset", crate::nr::knobs().preset);
    let knobs = crate::nr::knobs();
    map.set_f32(c"DLSSNR.Intensity", knobs.intensity);
    map.set_f32(c"DLSSNR.LocalToneStrength", knobs.tone);
    map.set_f32(c"DLSSNR.LocalStructureStrength", knobs.structure);
    map.set_f32(c"DLSSNR.SkinStructureStrength", knobs.skin);
    map.set_u32(c"DLSSNR.UseAutoMask", u32::from(knobs.auto_mask));
    map.set_u32(c"DLSSNR.MaskBlendMode", knobs.mask_blend);
    map.set_u32(c"DLSSNR.Style", knobs.style);
}

/// FAVELA: DLSS 5's stages 1 and 2 ([`crate::nr`]), in the experiment's
/// build alone, behind `LARP_DLSS5`, called where a dispatch
/// has been evaluated: stage 1 makes a feature once, on this list, and
/// lets it go again with the list's run; stage 2 keeps a feature of
/// the output's size in the context and evaluates it in place on the
/// upscaler's output. A refusal at either step ends it for the run,
/// and the frame goes out as it would have without it.
#[cfg(feature = "dlss5-experimento")]
fn neural_render(
    ngx: &Ngx,
    ctx: &Context,
    list: &crate::host::HostList,
    state: &mut crate::draw::State,
    e: &Evaluated,
    output: [u32; 2],
    reset: bool,
) {
    if !crate::nr::on_upscaler() {
        return;
    }
    let raw = list.list.as_raw();
    if crate::nr::stage() == 1 {
        // Stage 1: the making alone, once in the run.
        static TRIED: AtomicBool = AtomicBool::new(false);
        if TRIED.swap(true, Relaxed) {
            return;
        }
        let made = {
            let _held = lock();
            make_nr_feature(ngx, raw, output)
        };
        // The making records into the list, made or refused.
        state.after_foreign(list);
        if let Some(feature) = made {
            // The list's run holds it until it has run; its drop then
            // releases it, as an evaluated feature's does.
            list.hold(Box::new(Arc::new(feature)));
        }
        return;
    }
    // Stage 2: a feature of the output's size, then its evaluation.
    let mut made_here = false;
    let feature = {
        let mut slot = ctx.nr.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|f| f.output == output) {
            slot.clone()
        } else {
            let old = slot.take();
            drop(old);
            made_here = true;
            let made = {
                let _held = lock();
                make_nr_feature(ngx, raw, output)
            };
            *slot = made.map(Arc::new);
            slot.clone()
        }
    };
    if made_here {
        // The making records into the list, made or refused.
        state.after_foreign(list);
    }
    let Some(feature) = feature else { return };
    crate::cardzones::own(list, "layer: upscaler (DLSS NR)");
    let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
    let vectors = if ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0 { output } else { e.render };
    let result = {
        let _held = lock();
        set_nr_evaluation(&map, e, output, vectors, ctx.flags & FFX_DEPTH_INVERTED != 0, reset);
        // SAFETY: an open host list, a live feature and its map; the
        // resources are the upscaler's own, kept by the list.
        unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
    };
    // NGX left the list in a state of its own.
    state.after_foreign(list);
    // The list's run needs the feature: released only after it.
    list.hold(Box::new(feature));
    if !succeeded(result) {
        // The feature goes, and the experiment with it.
        let gone = ctx.nr.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(gone);
        crate::nr::end(crate::nr::End::Failed(result));
    }
}

/// What an evaluation on the finished frame takes (`crate::nr_final`).
pub(crate) struct NrFinal {
    /// The picture read, for shaders to read, and the one written, for
    /// unordered access: apart, unlike stage 2's.
    pub(crate) color: *mut c_void,
    pub(crate) output: *mut c_void,
    pub(crate) depth: *mut c_void,
    pub(crate) vectors: *mut c_void,
    pub(crate) size: [u32; 2],
    pub(crate) render: [u32; 2],
    pub(crate) vectors_size: [u32; 2],
    pub(crate) scale: [f32; 2],
    pub(crate) depth_inverted: bool,
    pub(crate) reset: bool,
}

/// Stage 3's feature, for the picture's size.
static NR_FINAL: Mutex<Option<Arc<Feature>>> = Mutex::new(None);

/// Stage 3's feature for a picture of `size`, the one there is or one made
/// on `list` (a resize lets the old one go; the lists that evaluated it
/// hold it until they have run). False: the core refused, said with its
/// own code, and the experiment has ended.
pub(crate) fn make_nr_final(list: &crate::host::HostList, size: [u32; 2]) -> bool {
    let Some(ngx) = NGX.get() else {
        crate::nr::end(crate::nr::End::Unfit("NGX is not ready".to_owned()));
        return false;
    };
    let mut slot = NR_FINAL.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_some_and(|f| f.output == size) {
        return true;
    }
    drop(slot.take());
    let made = {
        let _held = lock();
        make_nr_feature(ngx, list.list.as_raw(), size)
    };
    *slot = made.map(Arc::new);
    slot.is_some()
}

/// Evaluates stage 3's feature ([`make_nr_final`]) on `list`, with stage
/// 2's own parameters but for the two pictures. False: it failed, and the
/// experiment has ended. NGX leaves the list in a state of its own.
pub(crate) fn evaluate_nr_final(list: &crate::host::HostList, q: &NrFinal) -> bool {
    let (Some(ngx), Some(feature)) = (NGX.get(), NR_FINAL.lock().unwrap_or_else(|e| e.into_inner()).clone()) else {
        return false;
    };
    let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
    let e = Evaluated {
        color: q.color,
        out: q.output,
        depth: q.depth,
        vectors: q.vectors,
        exposure: None,
        jitter: [0.0; 2],
        scale: q.scale,
        render: q.render,
        frame_ms: 0.0,
        pre_exposure: 1.0,
    };
    let result = {
        let _held = lock();
        set_nr_evaluation(&map, &e, q.size, q.vectors_size, q.depth_inverted, q.reset);
        map.set_resource(c"DLSSNR.Color", q.color);
        // SAFETY: an open host list, a live feature and its map; the
        // textures are the caller's, kept by the list.
        unsafe { (ngx.evaluate)(list.list.as_raw(), feature.handle as *const c_void, map.params, std::ptr::null()) }
    };
    list.hold(Box::new(feature));
    if succeeded(result) {
        return true;
    }
    let gone = NR_FINAL.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(gone);
    crate::nr::end(crate::nr::End::Failed(result));
    false
}

/// A title resource's host copy, made readable as a draw's shader view is
/// (`draw.rs` `readable`): the title hands its upscaler inputs in a layout
/// shaders read them in.
fn input(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    input_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`input`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn input_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    if resource.is_null() {
        return None;
    }
    let aliased = crate::resource::alias_of(resource).is_some_and(|source| crate::texture::alias(list, resource, source));
    #[cfg(feature = "diagnostics")]
    if !aliased
        && let Some(t) = crate::resource::host_resource(resource)
        && crate::texture::title_written(t)
    {
        crate::texture::used(resource);
    }
    #[cfg(not(feature = "diagnostics"))]
    let _ = aliased;
    crate::list::uses(list, resource, NON_PIXEL_SHADER_RESOURCE);
    crate::resource::host_resource(resource)
}

/// The output's host copy: the title hands its upscaler an output in the
/// unordered access layout.
fn output(list: &crate::host::HostList, resource: This) -> Option<*mut c_void> {
    output_resource(list, resource).map(ID3D12Resource::as_raw)
}

/// As [`output`], the host copy itself (for [`crate::fsr`]).
pub(crate) fn output_resource<'a>(list: &crate::host::HostList, resource: This) -> Option<&'a ID3D12Resource> {
    const UNORDERED_ACCESS: u32 = 0x8;
    if resource.is_null() {
        return None;
    }
    crate::list::uses(list, resource, UNORDERED_ACCESS);
    crate::resource::host_resource(resource)
}

/// `ffxDispatch(context, description)`: on an FSR context the runtime's
/// dispatch ([`crate::fsr::dispatch`]), else DLSS evaluated where the
/// title's list stands.
pub extern "system" fn dispatch(context: *mut *mut c_void, desc: *const u8) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: evaluate");
    if context.is_null() || desc.is_null() {
        return FFX_PARAMETER;
    }
    if header_type(desc) != DISPATCH_UPSCALE {
        once_unknown("dispatch", header_type(desc));
        return FFX_UNKNOWN_DESCTYPE;
    }
    // SAFETY: the title's slot, holding what `create_context` wrote.
    let ctx = unsafe { context.read() };
    if ctx.is_null() {
        return FFX_PARAMETER;
    }
    // SAFETY: made by `create_context`, alive until the title destroys it.
    let ctx = unsafe { &*ctx.cast::<Context>() };
    let title_list = read::<usize>(desc, 0x10) as This;
    // `FfxApiResource`: the resource first, 0x30 bytes each.
    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, out) =
        (resource(0x18), resource(0x48), resource(0x78), resource(0xA8), resource(0x138));
    let mut jitter: [f32; 2] = [read(desc, 0x168), read(desc, 0x16C)];
    if ctx.fsr.is_none() && ctx.xess.is_none() && NGX.get().is_some_and(|ngx| ngx.negate_jitter) {
        jitter = [-jitter[0], -jitter[1]];
    }
    let scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let frame_ms: f32 = read(desc, 0x190);
    let pre_exposure: f32 = read(desc, 0x194);
    let reset = read::<u8>(desc, 0x198) != 0;
    let dispatch_flags: u32 = read(desc, 0x1AC);
    if dispatch_flags != 0 && ctx.fsr.is_none() && ctx.xess.is_none() {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(flags = format_args!("{dispatch_flags:#x}"), "DLSS: a dispatch has FidelityFX flags DLSS has no input for (said once)");
        }
    }
    for (i, v) in render.iter().chain(&upscale).enumerate() {
        SIZES[i].store(*v, Relaxed);
    }
    {
        let mut j = JITTER.lock().unwrap_or_else(|e| e.into_inner());
        let j = j.get_or_insert([f32::MAX, f32::MIN, f32::MAX, f32::MIN]);
        *j = [j[0].min(jitter[0]), j[1].max(jitter[0]), j[2].min(jitter[1]), j[3].max(jitter[1])];
    }
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                render = format_args!("{}x{}", render[0], render[1]),
                upscale = format_args!("{}x{}", upscale[0], upscale[1]),
                jitter = format_args!("{} {}", jitter[0], jitter[1]),
                motion_scale = format_args!("{} {}", scale[0], scale[1]),
                frame_ms,
                pre_exposure,
                reset,
                exposure_given = !exposure.is_null(),
                upscaler = if ctx.fsr.is_some() {
                    "FSR"
                } else if ctx.xess.is_some() {
                    "XeSS"
                } else {
                    "DLSS"
                },
                "upscaler: the title's first upscaler dispatch"
            );
        }
    }
    #[cfg(feature = "diagnostics")]
    asked(
        Asked {
            resources: [color, depth, vectors, exposure, out].map(|r| r as usize),
            sizes: [render[0], render[1], upscale[0], upscale[1]],
            reset,
            sound: [pre_exposure.is_finite() && pre_exposure > 0.0, frame_ms.is_finite() && frame_ms > 0.0],
        },
        pre_exposure,
        frame_ms,
    );
    if let Some(fsr) = &ctx.fsr {
        return crate::fsr::dispatch(fsr, ctx.flags, desc, title_list);
    }
    // FAVELA: on a context made for XeSS, Intel's runtime records it.
    if let Some(x) = &ctx.xess {
        return xess_dispatch(ctx, x, desc, title_list);
    }
    let Some(ngx) = NGX.get() else { return FFX_ERROR };
    let (frame, asked) = (crate::frame::current(), reset);
    let reset = if reset_after_gap() { ctx.history.drops(frame, asked) } else { asked };
    // FAVELA (16/12): the frame after one recovered drops the history
    // ([`recover`]; Kelvaroq's `restart`). Never set with it off.
    let restarted = recovery_on() && ctx.restart.swap(false, Relaxed);
    let reset = reset || restarted;
    let mut code = FFX_ERROR;
    let mut ran = false;
    let (title_depth, title_vectors) = (depth, vectors);
    // FAVELA: Ray Reconstruction where it is asked for (`crate::rr`); with
    // it off (the default) nothing below is of it but this read and one more.
    let rr_asked = crate::rr::asked();
    if rr_asked && asked {
        // The title's reset comes after this frame's bindings: they stay,
        // what was noted before goes.
        crate::rr::camera_cut();
    }
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): an upscaler's work ends a run of draws.
    crate::prepparts::broke(title_list, crate::prepparts::Why::Layer);
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        let found = (input(list, color), input(list, depth), input(list, vectors), output(list, out));
        let (Some(color), Some(depth), Some(vectors), Some(out)) = found else {
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    colour = found.0.is_some(),
                    depth = found.1.is_some(),
                    motion_vectors = found.2.is_some(),
                    output = found.3.is_some(),
                    "DLSS: a dispatch recorded nothing; a resource the title named has no host copy (false), and the \
                     output keeps what it had (said once; counted)"
                );
            }
            return;
        };
        let exposure = input(list, exposure);
        if exposure.is_none() {
            NO_EXPOSURE.fetch_add(1, Relaxed);
        }
        let raw = list.list.as_raw();
        let wanted_render = [ctx.max_render[0].max(render[0]), ctx.max_render[1].max(render[1])];
        let evaluated = Evaluated { color, out, depth, vectors, exposure, jitter, scale, render, frame_ms, pre_exposure };
        // FAVELA: Ray Reconstruction in Super Resolution's place, where it is
        // asked for and this frame has its guides ([`ray_reconstruct`]).
        // (And where the rules let it, `LARP_RR_NEEDS_RT`, `LARP_RR_LEAST_LINES`:
        // by the most lines the context renders, not this frame's, or a
        // resolution that moves across the bound would make and drop the
        // feature again and again.)
        let rr_let = rr_asked && crate::rr::lets(wanted_render[1]);
        let reconstructed = if rr_let {
            let reactive = input(list, resource(0xD8));
            // FAVELA (16/12): only a mask NGX can read reaches it; one in
            // unordered access is taken out of it until this goes, after
            // the evaluation ([`checked_mask`], `LARP_DLSS_MASK_CHECK`).
            // (Joined to the transparency mask, both are read by a pass
            // of ours: both are checked, `LARP_DLSS_MASK_COMBINE`.)
            let glass = resource(TRANSPARENCY_MASK);
            let join = crate::rr::masks::on() && !glass.is_null() && glass != resource(0xD8);
            let mask = checked_mask(list, resource(0xD8), reactive, render, join || mask_check_on());
            let reactive = mask.resource;
            let glass = join.then(|| checked_mask(list, glass, input(list, glass), render, true));
            ray_reconstruct(
                ngx,
                ctx,
                list,
                state,
                &evaluated,
                &Reconstructed {
                    wanted_render,
                    upscale,
                    auto_exposure: ctx.flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none(),
                    reactive,
                    transparency: glass.as_ref().and_then(|g| g.resource),
                    reset,
                    planes: [read(desc, 0x19C), read(desc, 0x1A0)],
                    fov: read(desc, 0x1A4),
                },
            )
        } else {
            None
        };
        // Its feature and guides go once it is no longer to run (turned
        // off, given up, or paused for want of room).
        if reconstructed.is_none() && ctx.rr_made.load(Relaxed) && !(crate::rr::ready() && rr_let) {
            let idle = ctx.rr.lock().unwrap_or_else(|e| e.into_inner()).feature.take();
            if idle.is_some() {
                crate::rr::release_guides();
            }
            drop(idle);
        }
        if rr_let && rr_hold_frames() > 0 {
            let presents = crate::queue::presented();
            let mut held = ctx.rr_last.lock().unwrap_or_else(|e| e.into_inner());
            held.0 += 1;
            let dispatch = held.0;
            if reconstructed.is_some() {
                held.1 = Some(RrPicture { dispatch, presents, output: out as usize });
            } else if let Some(last) = held.1
                && crate::rr::ready()
                && last.can_hold(
                    rr_hold_frames(),
                    (dispatch, presents),
                    out as usize,
                    reset,
                    ctx.feature.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
                )
            {
                static HELD: AtomicU64 = AtomicU64::new(0);
                let times = HELD.fetch_add(1, Relaxed) + 1;
                if times.is_power_of_two() {
                    tracing::info!(
                        target: "larp_gpu::host",
                        times,
                        "Ray Reconstruction: its last picture kept for a short miss (LARP_RR_HOLD_FRAMES; said at 1, 2, 4, ... times)"
                    );
                }
                // Nothing recorded: the output keeps what it had.
                return;
            }
        }
        let (result, reset) = if let Some(reset) = reconstructed {
            (NGX_SUCCESS, reset)
        } else {
        // (Super Resolution, as before Ray Reconstruction: its block is not
        // indented again.)
        // Ray Reconstruction evaluated the last frame: this feature's
        // history is of frames ago (never so with it off).
        let reset = reset || crate::rr::switching(false);
        // The feature for these sizes, made on this list if it is not yet.
        // NGX's creation records into the list (`make_feature`), failed or
        // not: the list's state is NGX's from then on.
        let mut made_here = false;
        let (feature, old) = {
            let mut slot = ctx.feature.lock().unwrap_or_else(|e| e.into_inner());
            // With no exposure texture the feature finds the exposure.
            let auto_exposure = ctx.flags & FFX_AUTO_EXPOSURE != 0 || exposure.is_none();
            let fits = slot.as_ref().is_some_and(|f| {
                f.output == upscale
                    && render[0] <= f.render[0]
                    && render[1] <= f.render[1]
                    && (f.auto_exposure || !auto_exposure)
            });
            let asked = (wanted_render, upscale, auto_exposure);
            let mut refused = ctx.refused.lock().unwrap_or_else(|e| e.into_inner());
            if fits {
                (slot.clone(), None)
            } else if *refused == Some(asked) {
                (None, slot.take())
            } else {
                made_here = true;
                let made = {
                    let _held = lock();
                    make_feature(ngx, ctx, raw, wanted_render, upscale, auto_exposure, None)
                };
                *refused = made.is_none().then_some(asked);
                let feature = made.map(Arc::new);
                let old = std::mem::replace(&mut *slot, feature.clone());
                (feature, old)
            }
        };
        // The context's share of a feature replaced goes outside the lock.
        drop(old);
        let Some(feature) = feature else {
            if made_here {
                // A failed creation may have set heaps, a root signature or
                // a pipeline of NGX's: the title's next draw sets its own.
                state.after_foreign(list);
            }
            // FAVELA (16/12): the native colour in the output's place, and
            // the next evaluation resets ([`recover`]).
            recover(ctx, list, state, &evaluated, upscale, "the feature could not be made");
            return;
        };
        crate::cardzones::own(list, "layer: upscaler (DLSS)");
        let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
        let result = {
            let _held = lock();
            set_evaluation(&map, &evaluated, reset);
            // SAFETY: an open host list, a live feature and its map.
            unsafe { (ngx.evaluate)(raw, feature.handle as *const c_void, map.params, std::ptr::null()) }
        };
        // NGX left the list in a state of its own.
        state.after_foreign(list);
        // The list's run needs the feature: released only after it.
        list.hold(Box::new(feature));
        if succeeded(result) {
            crate::rr::took(false);
        }
        (result, reset)
        };
        if succeeded(result) {
            EVALUATED.fetch_add(1, Relaxed);
            if reset && !asked {
                static TIMES: AtomicU64 = AtomicU64::new(0);
                let times = TIMES.fetch_add(1, Relaxed) + 1;
                if times.is_power_of_two() {
                    tracing::info!(
                        times,
                        frames = frame.saturating_sub(ctx.history.last.load(Relaxed)),
                        "DLSS: its history dropped, it is of some frames ago (a menu, a load) or the title's reset came                          with a dispatch that was not evaluated (LARP_DLSS_RESET_GAP; said at 1, 2, 4, ... times)"
                    );
                }
            }
            ctx.history.evaluated(frame);
            // FAVELA: DLSS 5's stages 1 and 2, the experiment's alone.
            #[cfg(feature = "dlss5-experimento")]
            neural_render(ngx, ctx, list, state, &evaluated, upscale, reset);
            // DLSS 5 takes this frame's depth and motion vectors to the
            // finished picture (it returns at once where it is not on).
            crate::nr_final::dispatched(
                list,
                title_depth,
                title_vectors,
                render,
                if ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0 { upscale } else { render },
                scale,
                ctx.flags & FFX_DEPTH_INVERTED != 0,
                reset,
            );
            RESETS.fetch_add(u64::from(reset), Relaxed);
            code = FFX_OK;
            // (made off this thread, for a later frame that fails: [`recover`])
            if recovery_on()
                && let Some(host) = crate::host::host()
            {
                recovery::prepare(&host.device);
            }
            crate::sharpen::record(list, state, out, ctx.flags & FFX_HDR != 0);
            // The frame's depth, motion vectors and camera, for the frame
            // generated at its present.
            crate::dlssfg::dispatched(
                list,
                title_list,
                &crate::dlssfg::Dispatched {
                    depth: title_depth,
                    vectors: title_vectors,
                    render,
                    upscale,
                    vectors_scale: scale,
                    jitter,
                    reset,
                    planes: [read(desc, 0x19C), read(desc, 0x1A0)],
                    fov: read(desc, 0x1A4),
                    depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
                    vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                    vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
                },
            );
        } else {
            once_failed("evaluating", result);
            // FAVELA (16/12): the native colour in the output's place, and
            // the next evaluation resets ([`recover`]).
            recover(ctx, list, state, &evaluated, upscale, "the evaluation failed");
            // (no inputs from an earlier dispatch on this list for its frame's generation,
            // VODKA #1143)
            crate::dlssfg::missed_upscale(title_list);
        }
    });
    // A reset owed by a recovered frame that no evaluation had stays owed.
    if restarted && code != FFX_OK {
        ctx.restart.store(true, Relaxed);
    }
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                list = format_args!("{:#x}", title_list as usize),
                "DLSS: a dispatch recorded nothing; the list the title named has no host list, and the output keeps \
                 what it had (said once; counted)"
            );
        }
    }
    code
}

/// FAVELA: `ffxDispatch` on a context made for XeSS: the title's description
/// read as the DLSS path reads it, recorded by Intel's runtime where the
/// dispatch stands ([`crate::xess::dispatch`]); then the layer's sharpening
/// and frame generation's inputs, as after a DLSS evaluation.
fn xess_dispatch(ctx: &Context, x: &crate::xess::Context, desc: *const u8, title_list: This) -> u32 {
    let resource = |offset: usize| read::<usize>(desc, offset) as This;
    let (color, depth, vectors, exposure, out) =
        (resource(0x18), resource(0x48), resource(0x78), resource(0xA8), resource(0x138));
    let jitter: [f32; 2] = [read(desc, 0x168), read(desc, 0x16C)];
    let scale: [f32; 2] = [read(desc, 0x170), read(desc, 0x174)];
    let render: [u32; 2] = [read(desc, 0x178), read(desc, 0x17C)];
    let upscale: [u32; 2] = [read(desc, 0x180), read(desc, 0x184)];
    let pre_exposure: f32 = read(desc, 0x194);
    let asked = read::<u8>(desc, 0x198) != 0;
    let planes: [f32; 2] = [read(desc, 0x19C), read(desc, 0x1A0)];
    let fov: f32 = read(desc, 0x1A4);
    let frame = crate::frame::current();
    let reset = if reset_after_gap() { ctx.history.drops(frame, asked) } else { asked };
    let mut d = crate::xess::Dispatch {
        color,
        depth,
        vectors,
        exposure,
        reactive: std::ptr::null_mut(),
        output: out,
        jitter,
        vectors_scale: scale,
        render,
        upscale,
        pre_exposure,
        reset,
    };
    let mut code = FFX_ERROR;
    let mut ran = false;
    // FAVELA 22/12 (`LARP_PREP_PARTS_CENSUS`): an upscaler's work ends a run of draws.
    crate::prepparts::broke(title_list, crate::prepparts::Why::Layer);
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        // The mask is taken to a layout XeSS can read until the dispatch is recorded
        // ([`checked_mask`]), where it is asked for (`LARP_XESS_REACTIVE`).
        let mask = crate::xess::reactive_wanted().then(|| {
            let title = resource(0xD8);
            checked_mask(list, title, input(list, title), render, true)
        });
        d.reactive = mask.as_ref().and_then(|m| m.resource).unwrap_or(std::ptr::null_mut());
        let dispatched = crate::xess::dispatch(x, list, state, &d);
        drop(mask);
        if dispatched.is_err() {
            // (no inputs from an earlier dispatch on this list for its frame's generation)
            crate::dlssfg::missed_upscale(title_list);
            return;
        }
        ctx.history.evaluated(frame);
        RESETS.fetch_add(u64::from(reset), Relaxed);
        code = FFX_OK;
        if let Some(host_out) = output(list, out) {
            crate::sharpen::record(list, state, host_out, ctx.flags & FFX_HDR != 0);
        }
        // The frame's depth, motion vectors and camera, for the frame
        // generated at its present.
        crate::dlssfg::dispatched(
            list,
            title_list,
            &crate::dlssfg::Dispatched {
                depth,
                vectors,
                render,
                upscale,
                vectors_scale: scale,
                jitter,
                reset,
                planes,
                fov,
                depth_inverted: ctx.flags & FFX_DEPTH_INVERTED != 0,
                vectors_jittered: ctx.flags & FFX_MV_JITTERED != 0,
                vectors_at_output: ctx.flags & FFX_DISPLAY_RESOLUTION_MV != 0,
            },
        );
    });
    if !ran {
        SKIPPED.fetch_add(1, Relaxed);
    }
    code
}

// SAFETY: two integers that name NGX objects; they are used under `LOCK`.
unsafe impl Send for Feature {}
// SAFETY: as above.
unsafe impl Sync for Feature {}

/// The report's line (diagnostics builds): what was counted since the last.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    if NGX.get().is_none() && !crate::fsr::ready() && !crate::xess::loaded() {
        return;
    }
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    let jitter = JITTER.lock().unwrap_or_else(|e| e.into_inner()).take();
    let jitter = jitter.map_or("none".to_owned(), |j| format!("x {:.3}..{:.3}, y {:.3}..{:.3}", j[0], j[1], j[2], j[3]));
    let s: Vec<u32> = SIZES.iter().map(|v| v.load(Relaxed)).collect();
    let pre = PRE_EXPOSURE.lock().unwrap_or_else(|e| e.into_inner()).take();
    let pre = pre.map_or("none".to_owned(), |(p, bad)| format!("{}..{}, {bad} not finite", p[0], p[1]));
    let fsr = format!("{}; {}", crate::fsr::report(frames), crate::xess::report(frames));
    tracing::debug!(
        "  upscaler (LARP_UPSCALER) per frame: DLSS {:.2} evaluated, {:.2} failed, {:.2} resets, {:.2} dispatches \
         with nothing recorded (no host list or resource), {:.2} without an exposure texture; {fsr}; queries {:.2} \
         phase counts, {:.2} jitters, {:.2} memory, {:.2} other; jitter passed {jitter}; pre-exposure passed {pre}; \
         last render {}x{}, output {}x{}; since the start {} DLSS features made, {} released, {} mode picks answered \
         with FidelityFX, {} failed frames written by bilinear (LARP_DLSS_RECOVERY{}), {} reactive masks not given to \
         NGX and {} taken out of unordered access (LARP_DLSS_MASK_CHECK)",
        per(&EVALUATED),
        per(&FAILED),
        per(&RESETS),
        per(&SKIPPED),
        per(&NO_EXPOSURE),
        per(&QUERIES[0]),
        per(&QUERIES[1]),
        per(&QUERIES[2]),
        per(&QUERIES[3]),
        s[0],
        s[1],
        s[2],
        s[3],
        CREATED.load(Relaxed),
        RELEASED.load(Relaxed),
        FORCED.load(Relaxed),
        RECOVERED.load(Relaxed),
        recovery::given_up().map_or(String::new(), |why| format!("; given up: {why}")),
        MASK_REFUSED.load(Relaxed),
        MASK_MOVED.load(Relaxed),
    );
}

// Ported from Androtim/MiniXS c7ae275 (PR #490), crates/larp-gpu/src/dlss.rs
// (GPL-3.0-or-later; the idea is larpcity/larp #1416). Also used by FSR (`crate::fsr`)
// and by frame generation's inputs (`crate::dlssfg::dispatched`).

/// Replaces non-finite jitter offsets with `0.0` before passing to NGX.
pub(crate) fn sanitize_jitter(jitter: [f32; 2]) -> [f32; 2] {
    jitter.map(|v| if v.is_finite() { v } else { 0.0 })
}

/// Replaces zero (`±0.0`) or non-finite motion-vector scale components with `1.0`
/// before passing to NGX, preserving valid negative scales.
pub(crate) fn sanitize_mv_scale(scale: [f32; 2]) -> [f32; 2] {
    scale.map(|v| if v.is_finite() && v != 0.0 { v } else { 1.0 })
}

/// FAVELA: FSR's motion-vector scale, as the title gives it to its FidelityFX: only a
/// non-finite component becomes `1.0` (a zero is the title's, passed as before).
pub(crate) fn sanitize_fsr_mv_scale(scale: [f32; 2]) -> [f32; 2] {
    scale.map(|v| if v.is_finite() { v } else { 1.0 })
}

/// Replaces non-positive/non-finite pre-exposure and negative/non-finite frame deltas.
pub(crate) fn sanitize_scalars(pre_exposure: f32, frame_ms: f32) -> (f32, f32) {
    let pre = if pre_exposure.is_finite() && pre_exposure > 0.0 {
        pre_exposure
    } else {
        1.0
    };
    let delta = if frame_ms.is_finite() && frame_ms >= 0.0 {
        frame_ms
    } else {
        16.667
    };
    (pre, delta)
}

#[cfg(test)]
mod sanitize_tests {
    use super::{sanitize_fsr_mv_scale, sanitize_jitter, sanitize_mv_scale, sanitize_scalars};

    #[test]
    fn sanitizes_nonfinite_and_out_of_range_dlss_scalars() {
        assert_eq!(sanitize_jitter([0.25, -0.5]), [0.25, -0.5]);
        assert_eq!(sanitize_jitter([f32::NAN, f32::INFINITY]), [0.0, 0.0]);
        assert_eq!(sanitize_jitter([f32::NEG_INFINITY, 0.125]), [0.0, 0.125]);

        assert_eq!(sanitize_mv_scale([1.0, 2.0]), [1.0, 2.0]);
        assert_eq!(sanitize_mv_scale([-1.0, -0.5]), [-1.0, -0.5]);
        assert_eq!(sanitize_mv_scale([0.0, -0.0]), [1.0, 1.0]);
        assert_eq!(sanitize_mv_scale([f32::NAN, f32::INFINITY]), [1.0, 1.0]);
        assert_eq!(sanitize_mv_scale([f32::NEG_INFINITY, -0.25]), [1.0, -0.25]);

        assert_eq!(sanitize_scalars(2.5, 8.3), (2.5, 8.3));
        assert_eq!(sanitize_scalars(1.0, 0.0), (1.0, 0.0));
        assert_eq!(sanitize_scalars(0.0, -1.0), (1.0, 16.667));
        assert_eq!(sanitize_scalars(-0.5, f32::NAN), (1.0, 16.667));
        assert_eq!(sanitize_scalars(f32::NAN, f32::INFINITY), (1.0, 16.667));
        assert_eq!(sanitize_scalars(f32::INFINITY, f32::NEG_INFINITY), (1.0, 16.667));
    }

    /// FAVELA: valid values pass bit for bit (no change where nothing is wrong), and FSR keeps
    /// a zero scale as the title gave it.
    #[test]
    fn valid_values_pass_unchanged_and_fsr_keeps_a_zero_scale() {
        for v in [0.0f32, -0.0, 1e-30, -3.5, 1e30] {
            assert_eq!(sanitize_jitter([v, v])[0].to_bits(), v.to_bits());
        }
        for v in [1e-30f32, -3.5, 1e30, -1920.0] {
            assert_eq!(sanitize_mv_scale([v, v])[0].to_bits(), v.to_bits());
            assert_eq!(sanitize_fsr_mv_scale([v, v])[0].to_bits(), v.to_bits());
        }
        assert_eq!(sanitize_fsr_mv_scale([0.0, -0.0]).map(f32::to_bits), [0.0f32.to_bits(), (-0.0f32).to_bits()]);
        assert_eq!(sanitize_fsr_mv_scale([f32::NAN, f32::NEG_INFINITY]), [1.0, 1.0]);
        let (pre, ms) = sanitize_scalars(1e-30, 1e30);
        assert_eq!((pre.to_bits(), ms.to_bits()), (1e-30f32.to_bits(), 1e30f32.to_bits()));
    }
}

#[cfg(test)]
mod native_tests {
    use super::*;
    use crate::console::{self, Console};

    fn own(scale: f32, upscaler: u32) -> f32 {
        own_scale_of(u64::from(scale.to_bits()) | u64::from(upscaler) << UPSCALER_SHIFT)
    }

    /// FAVELA 14/12: XeSS asked for and not there (no library, the card
    /// refused it, or it gave up) leaves the upscaler asked before it.
    #[test]
    fn xess_falls_back_to_the_upscaler_asked_before_it() {
        let all = |_: u32| true;
        let none = |_: u32| false;
        // DLSS or FSR before it, where ready.
        assert_eq!(fallback_for_xess(DLSS, all, FSR), DLSS);
        assert_eq!(fallback_for_xess(FSR, all, DLSS), FSR);
        // The title's own before it stays the title's own.
        assert_eq!(fallback_for_xess(OWN, all, DLSS), OWN);
        // Nothing before it (XeSS from the start), or one no longer ready:
        // the default.
        assert_eq!(fallback_for_xess(DEFAULT, all, DLSS), DLSS);
        assert_eq!(fallback_for_xess(FSR, none, OWN), OWN);
        assert_eq!(fallback_for_xess(XESS, all, FSR), FSR, "never XeSS itself");
    }

    /// FAVELA 12/12: native without DLSS or FSR is the title's own upscaler
    /// at the output's size; any other mode, or native under DLSS (DLAA) or
    /// FSR (Native AA), leaves the title's own at its 2/3, the very value its
    /// code stores (so the stub changes nothing until native is asked).
    #[test]
    fn native_is_the_titles_own_at_full_size_only_without_dlss_or_fsr() {
        assert_eq!(own(1.0, OWN), 1.0);
        assert_eq!(own(NATIVE, OWN), 1.0);
        for scale in [0.85, 2.0 / 3.0, 0.5, 1.0 / 3.0] {
            assert_eq!(own(scale as f32, OWN), TITLE_OWN_SCALE, "{scale}");
        }
        assert_eq!(own(1.0, DLSS), TITLE_OWN_SCALE);
        assert_eq!(own(1.0, FSR), TITLE_OWN_SCALE);
        // (the title's immediate, `larp_game::hooks::OWN_SCALE_STORE`'s last four bytes)
        assert_eq!(TITLE_OWN_SCALE.to_bits(), 0x3F2A_AAAB);
        assert_eq!(TITLE_OWN_SCALE.to_le_bytes(), [0xAB, 0xAA, 0x2A, 0x3F]);
        assert_eq!(perf_quality(1.0), 5, "DLAA");
        assert_eq!(perf_quality(2.0 / 3.0), 2, "Quality");
    }

    /// Series S DLAA (vodka bc10254c): only DLSS at exactly 1.0, at an
    /// output of the 16:9 list up to 1440p whose pools were patched.
    #[test]
    fn a_series_s_renders_natively_only_with_dlss_at_a_ready_listed_output() {
        use crate::console::Console::{SeriesS, SeriesX};
        for output in [(1280, 720), (1664, 936), (1920, 1080), (2560, 1440), (1600, 900), (1280, 800), (1680, 1050), (1920, 1200)] {
            assert_eq!(resolved_scale(1.0, SeriesS, DLSS, Some(output)), 1.0, "{output:?}");
            assert_eq!(resolved_scale(1.0, SeriesS, FSR, Some(output)), QUALITY, "FSR {output:?}");
            assert_eq!(resolved_scale(1.0, SeriesS, OWN, Some(output)), QUALITY, "own {output:?}");
            assert_eq!(resolved_scale(0.99, SeriesS, DLSS, Some(output)), QUALITY, "near-native {output:?}");
        }
        assert_eq!(resolved_scale(1.0, SeriesS, DLSS, Some((3840, 2160))), QUALITY, "4K");
        assert_eq!(resolved_scale(1.0, SeriesS, DLSS, Some((3440, 1440))), QUALITY, "wide");
        assert_eq!(resolved_scale(1.0, SeriesS, DLSS, Some((2560, 1600))), QUALITY, "16:10 past 1440 lines");
        assert_eq!(resolved_scale(1.0, SeriesS, DLSS, None), QUALITY, "pools not ready");
        assert_eq!(resolved_scale(1.0, SeriesX, OWN, None), 1.0, "the Series X as before");
        assert_eq!(resolved_scale(0.5, SeriesS, DLSS, None), 0.5);
        // Native (DLAA, FSR Native AA) renders the output rectangle itself
        // (larpcity/larp #6803 for FSR); scaled modes keep the grid.
        assert_eq!(scaled_size(1920, 1080, 1.0, DLSS), (1920, 1080));
        assert_eq!(scaled_size(1920, 1080, 1.0, FSR), (1920, 1080));
        assert_eq!(scaled_size(1664, 936, 1.0, FSR), (1664, 936));
        assert_eq!(scaled_size(2560, 1440, 2.0 / 3.0, DLSS), (1712, 960));
        assert_eq!(scaled_size(1920, 1080, 2.0 / 3.0, FSR), (1280, 720));
    }

    /// The render size for an output and a scale asked for.
    fn rendered(width: i32, height: i32, scale: f32, upscaler: u32) -> (i32, i32) {
        scaled_size(width, height, lit_scale(width, height, scale), upscaler)
    }

    /// larpcity/larp #6127 (#6093): native at 5120x1440 was dark right of
    /// x = 4096, where the title's tile list wraps.
    #[test]
    fn a_render_size_stays_within_the_tiles_the_lighting_lists() {
        assert_eq!(rendered(5120, 1440, 1.0, DLSS), (4096, 1152));
        assert_eq!(rendered(5120, 1440, 1.0, FSR), (4096, 1152));
        assert_eq!(rendered(5120, 2880, 1.0, DLSS), (4096, 2304));
        assert_eq!(rendered(7680, 2160, 2.0 / 3.0, DLSS), (4096, 1152));
        for (width, height) in [(5120, 1440), (5120, 2160), (5120, 2880), (7680, 2160), (7680, 4320), (2160, 5120)] {
            for scale in [1.0, 0.95, 0.81, 0.8, 0.77, 0.58, 1.0 / 3.0] {
                for upscaler in [DLSS, FSR] {
                    let (w, h) = rendered(width, height, scale, upscaler);
                    let tile = [(w - 1) / GRID, (h - 1) / GRID];
                    assert!(tile.iter().all(|&t| t < MAX_TILES), "{width}x{height} at {scale}: {w}x{h}");
                    // What the title lists for the last tile reads back as it.
                    let listed = tile[1] << 8 | tile[0];
                    assert_eq!([listed & 0xff, listed >> 8], tile);
                }
            }
        }
    }

    /// Outputs the lighting reaches whole render what was asked, native DLAA
    /// at the output rectangle itself included.
    #[test]
    fn a_render_size_the_lighting_reaches_is_the_one_asked_for() {
        assert_eq!(rendered(5120, 1440, 0.77, DLSS), (3936, 1104));
        assert_eq!(rendered(5120, 1440, 2.0 / 3.0, DLSS), (3408, 960));
        assert_eq!(rendered(5120, 1440, 0.58, DLSS), (2976, 832));
        assert_eq!(rendered(5120, 1440, 0.5, DLSS), (2560, 720));
        for (width, height) in [(1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160), (4096, 2160)] {
            for scale in [1.0, 0.77, 2.0 / 3.0, 0.5] {
                assert_eq!(lit_scale(width, height, scale), scale, "{width}x{height} at {scale}");
            }
        }
        assert_eq!(rendered(3840, 2160, 1.0, DLSS), (3840, 2160));
        assert_eq!(rendered(1920, 1080, 1.0, DLSS), (1920, 1080));
    }

    /// Without the pools ready for the output (as in this test), native is
    /// answered as Quality on a Series S, and the menu says why.
    #[test]
    fn a_series_s_takes_quality_for_native() {
        let (was_console, was_scale) = (console::current(), ASKED_SCALE.load(Relaxed));
        ask_scale(1.0);
        console::set(Console::SeriesS);
        assert_eq!(asked_scale(), QUALITY);
        assert!(native_refused());
        assert!(own_scale_of(asked_for() & !(u64::from(u32::MAX) << UPSCALER_SHIFT)) < NATIVE);
        assert!(status().contains(larp_core::i18n::text("status.native_series_s")));
        console::set(Console::SeriesX);
        assert_eq!(asked_scale(), 1.0);
        assert!(!native_refused());
        // (a mode below native is the same on both)
        ask_scale(0.5);
        console::set(Console::SeriesS);
        assert_eq!(asked_scale(), 0.5);
        assert!(!native_refused());
        console::set(was_console);
        ASKED_SCALE.store(was_scale, Relaxed);
    }
}

#[cfg(test)]
mod choice_tests {
    use super::{CHOICE_STANDS, Choice};
    use std::time::{Duration, Instant};

    /// Four modes on the way to one, half a second apart, are one reset; the
    /// menu closed, or none open, is at once; and back at what the title
    /// has, nothing is asked for.
    #[test]
    fn the_title_takes_a_choice_once_it_stands_or_the_menu_closes() {
        let begun = Instant::now();
        let at = |ms: u64| begun + Duration::from_millis(ms);
        let stands = CHOICE_STANDS.as_millis() as u64;
        let mut c = Choice { asked: 0, since: None };
        assert!(!c.stands(1, 1, at(0), || panic!("nothing is asked")));
        for (i, asked) in [2, 3, 4, 5].into_iter().enumerate() {
            let now = 100 + 500 * i as u64;
            assert!(!c.stands(1, asked, at(now), || true));
            assert!(!c.stands(1, asked, at(now + 499), || true), "{asked} was left for another");
        }
        assert!(!c.stands(1, 5, at(1600 + stands - 1), || true));
        assert!(c.stands(1, 5, at(1600 + stands), || true));
        // (asked for at every frame until the reset has taken it)
        assert!(c.stands(1, 5, at(1600 + stands + 16), || true));
        assert!(!c.stands(5, 5, at(4000), || true));
        // The same choice again is a new one.
        assert!(!c.stands(1, 5, at(4100), || true));
        assert!(c.stands(1, 5, at(4101), || false), "the menu closed");
        let mut c = Choice { asked: 0, since: None };
        assert!(c.stands(1, 2, at(0), || false), "no menu open");
    }
}

#[cfg(test)]
mod history_tests {
    use super::History;

    #[test]
    fn a_gap_of_more_than_two_frames_drops_the_history() {
        let h = History::default();
        // The first evaluation has none.
        assert!(!h.drops(500, false));
        h.evaluated(500);
        for frame in 500..=502 {
            assert!(!h.drops(frame, false), "{frame}");
        }
        assert!(h.drops(503, false));
        h.evaluated(503);
        assert!(!h.drops(504, false));
    }

    #[test]
    fn a_reset_is_owed_until_an_evaluation_has_it() {
        let h = History::default();
        h.evaluated(10);
        assert!(h.drops(11, true));
        // Not evaluated: the next one still has it.
        assert!(h.drops(12, false));
        h.evaluated(12);
        assert!(!h.drops(13, false));
    }
}

/// FAVELA: Ray Reconstruction's parameters and its feature's slot
/// ([`ray_reconstruct`]).
#[cfg(test)]
mod rr_tests {
    use super::{RrRequest, RrStep, preset_hints, rr_create_parameters, rr_fits, rr_step, view_to_clip};

    const QUALITY_4K: RrRequest =
        RrRequest { render: [2560, 1440], output: [3840, 2160], auto_exposure: false, packed: true };

    #[test]
    fn the_feature_is_ray_reconstruction_and_success_is_success() {
        // `nvsdk_ngx_defs.h`: SuperSampling 1, RayReconstruction 13; Result_Success 1.
        // Neural rendering (DLSS 5) is 18, the plugin's own backend's word for it.
        assert_eq!(super::NGX_FEATURE_SUPER_SAMPLING, 1);
        assert_eq!(super::NGX_FEATURE_RAY_RECONSTRUCTION, 13);
        assert_eq!(super::NGX_FEATURE_NEURAL_RENDERING, 18);
        assert!(super::succeeded(super::NGX_SUCCESS));
        assert!(!super::succeeded(0xBAD0_0000) && !super::succeeded(0xBAD0_0010));
    }

    #[test]
    fn creation_asks_the_unified_denoiser_with_hardware_depth() {
        let name = |c: &std::ffi::CStr| c.to_str().unwrap().to_owned();
        let packed: Vec<(String, i32)> = rr_create_parameters(true).iter().map(|(n, v)| (name(n), *v)).collect();
        assert_eq!(
            packed,
            [("DLSS.Denoise.Mode".to_owned(), 1), ("DLSS.Roughness.Mode".to_owned(), 1), ("DLSS.Use.HW.Depth".to_owned(), 1)]
        );
        let apart = rr_create_parameters(false);
        assert_eq!(name(apart[1].0), "DLSS.Roughness.Mode");
        assert_eq!(apart[1].1, 0, "the roughness in a texture of its own");
        assert_eq!((apart[0].1, apart[2].1), (1, 1));
    }

    #[test]
    fn each_feature_takes_its_own_preset_hints() {
        let names = |rr: bool| -> Vec<String> { preset_hints(rr).iter().map(|c| c.to_str().unwrap().to_owned()).collect() };
        let (sr, rr) = (names(false), names(true));
        assert_eq!(sr.len(), 6);
        assert!(sr.iter().all(|n| n.starts_with("DLSS.Hint.Render.Preset.")));
        assert!(rr.iter().all(|n| n.starts_with("RayReconstruction.Hint.Render.Preset.")));
        // The same six modes, in the same order.
        let mode = |n: &String| n.rsplit('.').next().unwrap().to_owned();
        assert_eq!(sr.iter().map(mode).collect::<Vec<_>>(), rr.iter().map(mode).collect::<Vec<_>>());
        assert_eq!(mode(&rr[0]), "DLAA");
        assert_eq!(mode(&rr[1]), "Quality");
    }

    #[test]
    fn a_feature_serves_smaller_render_sizes_of_the_same_output() {
        let asked = QUALITY_4K;
        assert!(rr_fits(&QUALITY_4K, &asked, [2560, 1440]));
        assert!(rr_fits(&QUALITY_4K, &asked, [1920, 1080]), "dynamic resolution below the feature's");
        assert!(!rr_fits(&QUALITY_4K, &asked, [2561, 1440]));
        assert!(!rr_fits(&QUALITY_4K, &asked, [2560, 1441]));
        assert!(!rr_fits(&QUALITY_4K, &RrRequest { output: [2560, 1440], ..asked }, [1706, 960]), "another output");
        assert!(!rr_fits(&QUALITY_4K, &RrRequest { packed: false, ..asked }, [2560, 1440]), "another roughness coding");
        // One made to find the exposure serves a frame that gives it; not the other way.
        assert!(!rr_fits(&QUALITY_4K, &RrRequest { auto_exposure: true, ..asked }, [2560, 1440]));
        let auto = RrRequest { auto_exposure: true, ..QUALITY_4K };
        assert!(rr_fits(&auto, &asked, [2560, 1440]));
    }

    #[test]
    fn a_feature_is_made_again_only_where_the_one_held_no_longer_fits() {
        let asked = QUALITY_4K;
        let render = [2560, 1440];
        assert_eq!(rr_step(None, &asked, render), RrStep::Make, "the first");
        assert_eq!(rr_step(Some(&QUALITY_4K), &asked, render), RrStep::Use);
        assert_eq!(rr_step(Some(&QUALITY_4K), &asked, [1920, 1080]), RrStep::Use, "dynamic resolution");
        // A change of mode (another render size for the same output): made anew, once.
        let performance = RrRequest { render: [1920, 1080], ..asked };
        assert_eq!(rr_step(Some(&performance), &asked, render), RrStep::Make);
        // After a refusal nothing is held: the request is made again, which
        // only happens once the pause of `crate::rr::creation_failed` is over.
        assert_eq!(rr_step(None, &asked, render), RrStep::Make);
    }

    #[test]
    fn view_to_clip_is_a_perspective_of_the_dispatchs_camera() {
        let fov = std::f32::consts::FRAC_PI_2;
        let m = view_to_clip([0.1, 1000.0], fov, 16.0 / 9.0, false).expect("a camera");
        assert!((m[1][1] - 1.0).abs() < 1e-6, "90 degrees up and down");
        assert!((m[0][0] - 9.0 / 16.0).abs() < 1e-6, "narrower across by the aspect");
        assert_eq!(m[2][3], -1.0, "w is the distance in front");
        assert_eq!(m[3][3], 0.0);
        // A point on the near plane has depth 0, one on the far plane 1 (row vectors, view looks down -z).
        let depth = |m: &[[f32; 4]; 4], z: f32| (z * m[2][2] + m[3][2]) / (z * m[2][3]);
        assert!(depth(&m, -0.1).abs() < 1e-4);
        assert!((depth(&m, -1000.0) - 1.0).abs() < 1e-4);
        // Inverted depth: near is 1 and far 0; the planes in either order.
        let inverted = view_to_clip([1000.0, 0.1], fov, 16.0 / 9.0, true).expect("a camera");
        assert!((depth(&inverted, -0.1) - 1.0).abs() < 1e-4);
        assert!(depth(&inverted, -1000.0).abs() < 1e-4);
        assert_eq!(inverted[0][0], m[0][0]);
    }

    #[test]
    fn what_is_no_camera_gives_no_matrix() {
        let fov = 1.0;
        assert!(view_to_clip([0.0, 1000.0], fov, 1.7, true).is_none(), "no near plane");
        assert!(view_to_clip([5.0, 5.0], fov, 1.7, true).is_none(), "no depth range");
        assert!(view_to_clip([0.1, f32::INFINITY], fov, 1.7, true).is_none());
        assert!(view_to_clip([0.1, f32::NAN], fov, 1.7, true).is_none());
        assert!(view_to_clip([0.1, 1000.0], 0.0, 1.7, true).is_none(), "no field of view");
        assert!(view_to_clip([0.1, 1000.0], 3.2, 1.7, true).is_none(), "more than half a turn");
        assert!(view_to_clip([0.1, 1000.0], fov, 0.0, true).is_none(), "no aspect");
        assert!(view_to_clip([0.1, 1000.0], fov, f32::NAN, true).is_none());
    }
}

/// FAVELA (16/12): the two switches and the reactive mask's check ported
/// from Kelvaroq 0.3.1-test.46 (GPL-3.0-or-later; [`recover`],
/// [`checked_mask`]).
#[cfg(test)]
mod kelvaroq_tests {
    use super::{MaskAccess, MaskRefusal, mask_access, mask_fits, mask_format_ok, switch_on};
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    fn mask(width: u64, height: u32, format: DXGI_FORMAT) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: width,
            Height: height,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        }
    }

    #[test]
    fn both_switches_are_off_unless_asked() {
        assert!(!switch_on(None), "not set: off (until the image proof)");
        for on in ["1", "on", "true", "yes", " 1 ", "ON", "True", "Yes"] {
            assert!(switch_on(Some(on)), "{on:?}");
        }
        for off in ["0", "off", "false", "no", "", "2", "anything", "00"] {
            assert!(!switch_on(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn a_mask_of_the_render_size_or_more_is_taken() {
        let render = [2560, 1440];
        assert_eq!(mask_fits(&mask(2560, 1440, DXGI_FORMAT_R8_UNORM), render), Ok(()));
        // Made for the most the title renders at, used at less.
        assert_eq!(mask_fits(&mask(3840, 2160, DXGI_FORMAT_R8_UNORM), render), Ok(()));
        assert_eq!(mask_fits(&mask(2559, 1440, DXGI_FORMAT_R8_UNORM), render), Err(MaskRefusal::Size));
        assert_eq!(mask_fits(&mask(2560, 1439, DXGI_FORMAT_R8_UNORM), render), Err(MaskRefusal::Size));
        assert_eq!(mask_fits(&mask(2560, 1440, DXGI_FORMAT_R8_UNORM), [0, 1440]), Err(MaskRefusal::Size));
    }

    #[test]
    fn a_mask_is_a_plain_2d_texture_shaders_may_read() {
        let render = [1920, 1080];
        let good = mask(1920, 1080, DXGI_FORMAT_R16_FLOAT);
        assert_eq!(mask_fits(&good, render), Ok(()));
        let cases = [
            D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..good },
            D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_BUFFER, ..good },
            D3D12_RESOURCE_DESC { MipLevels: 2, ..good },
            D3D12_RESOURCE_DESC { DepthOrArraySize: 2, ..good },
            D3D12_RESOURCE_DESC { SampleDesc: DXGI_SAMPLE_DESC { Count: 4, Quality: 0 }, ..good },
            D3D12_RESOURCE_DESC {
                Flags: D3D12_RESOURCE_FLAGS(
                    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL.0 | D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0,
                ),
                ..good
            },
        ];
        for (i, desc) in cases.iter().enumerate() {
            assert_eq!(mask_fits(desc, render), Err(MaskRefusal::Dimension), "case {i}");
        }
        // The dimension is said before the size.
        let small_volume = D3D12_RESOURCE_DESC { Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D, ..mask(8, 8, DXGI_FORMAT_R8_UNORM) };
        assert_eq!(mask_fits(&small_volume, render), Err(MaskRefusal::Dimension));
    }

    #[test]
    fn a_mask_is_of_a_colour_format_read_as_floats() {
        let render = [1920, 1080];
        for format in [
            DXGI_FORMAT_R8_UNORM,
            DXGI_FORMAT_R16_FLOAT,
            DXGI_FORMAT_R32_FLOAT,
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_FORMAT_R16G16B16A16_FLOAT,
            DXGI_FORMAT_R10G10B10A2_UNORM,
            DXGI_FORMAT_R11G11B10_FLOAT,
        ] {
            assert!(mask_format_ok(format), "{}", format.0);
            assert_eq!(mask_fits(&mask(1920, 1080, format), render), Ok(()), "{}", format.0);
        }
        // (typeless colour formats pass: NGX makes its own view, and a mask given today must still reach it)
        for format in [DXGI_FORMAT_R8_TYPELESS, DXGI_FORMAT_R16G16B16A16_TYPELESS] {
            assert!(mask_format_ok(format), "{}", format.0);
        }
        for format in [
            DXGI_FORMAT_UNKNOWN,
            DXGI_FORMAT_R8_UINT,
            DXGI_FORMAT_R32_UINT,
            DXGI_FORMAT_R16_SINT,
            DXGI_FORMAT_D32_FLOAT,
            DXGI_FORMAT_R24G8_TYPELESS,
            DXGI_FORMAT_BC4_UNORM,
            DXGI_FORMAT_NV12,
        ] {
            assert!(!mask_format_ok(format), "{}", format.0);
            assert_eq!(mask_fits(&mask(1920, 1080, format), render), Err(MaskRefusal::Format), "{}", format.0);
        }
    }

    #[test]
    fn a_mask_in_unordered_access_is_moved_for_the_read_and_one_unreadable_is_left_out() {
        use crate::barriers::{LAYOUT_COMMON, LAYOUT_COPY_DEST, LAYOUT_SHADER_RESOURCE, LAYOUT_UNDEFINED, LAYOUT_UNORDERED_ACCESS};
        assert_eq!(mask_access(Some(LAYOUT_SHADER_RESOURCE), false), MaskAccess::Read);
        assert_eq!(mask_access(Some(LAYOUT_COMMON), false), MaskAccess::Read);
        assert_eq!(mask_access(Some(1), false), MaskAccess::Read, "generic read");
        assert_eq!(mask_access(Some(21), false), MaskAccess::Read, "the direct queue's shader resource");
        assert_eq!(mask_access(Some(LAYOUT_UNORDERED_ACCESS), false), MaskAccess::Transition);
        assert_eq!(mask_access(Some(20), false), MaskAccess::Transition, "the direct queue's unordered access");
        assert_eq!(mask_access(Some(2), false), MaskAccess::Omit, "a render target");
        assert_eq!(mask_access(Some(LAYOUT_COPY_DEST), false), MaskAccess::Omit);
        assert_eq!(mask_access(Some(LAYOUT_UNDEFINED), false), MaskAccess::Omit, "nothing defined to read");
        // Not known: given as before; an alias view's copy is ours, readable.
        assert_eq!(mask_access(None, false), MaskAccess::Unknown);
        assert_eq!(mask_access(Some(LAYOUT_UNORDERED_ACCESS), true), MaskAccess::Read);
        assert_eq!(mask_access(None, true), MaskAccess::Read);
    }
}

#[cfg(test)]
mod rr_hold_tests {
    use super::RrPicture;

    /// skuza-oss/vodka 8ba2f2c (GPL-3.0), and the camera cut of ours.
    #[test]
    fn only_a_short_miss_keeps_the_last_picture_and_only_without_super_resolution() {
        let last = RrPicture { dispatch: 100, presents: 200, output: 1 };
        assert!(last.can_hold(8, (101, 201), 1, false, false));
        assert!(last.can_hold(8, (102, 202), 1, false, false));
        assert!(!last.can_hold(8, (103, 203), 1, false, false));
        // After a load the next dispatch is only one later.
        assert!(!last.can_hold(60, (101, 410), 1, false, false));
        assert!(!last.can_hold(8, (109, 201), 1, false, false));
        assert!(!last.can_hold(8, (101, 201), 2, false, false), "another output");
        assert!(!last.can_hold(8, (101, 201), 1, false, true), "Super Resolution is there");
        assert!(!last.can_hold(8, (101, 201), 1, true, false), "a camera cut");
        assert!(!last.can_hold(0, (101, 201), 1, false, false), "off");
        assert!(!last.can_hold(8, (101, 199), 1, false, false));
    }
}
