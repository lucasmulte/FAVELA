//! Frame generation between the title's presented frames, by one of two
//! generators: NVIDIA's DLSS frame generation, or AMD's FSR frame
//! generation ([`crate::fsrfg`]). How many frames are generated to each of
//! the title's (none, or one to five: 2x to 6x) and by which
//! generator are asked for at any time ([`ask`], [`ask_generator`], from the
//! layer's settings: at the start and from its menu), within what the
//! generator offers ([`offered`]: DLSS what the card and driver say,
//! `DLSSG.MultiFrameCountMax`, five at most; FSR one); off until
//! asked. Unless one is named, DLSS generates where NGX offers frame
//! generation, else FSR where AMD's runtime does. Either generator works
//! with either of the layer's upscalers: both answer the title's upscaler
//! dispatch, which gives frame generation its inputs.
//!
//! DLSS's feature is NGX's frame generation, made and evaluated through the
//! same core the upscaler uses ([`crate::dlss`]); nothing of NVIDIA's is
//! linked. FSR's context is made and driven through AMD's runtime
//! ([`crate::ffx`]). Both write into the same pictures of ours, and need
//! the same three things of each of the title's frames:
//!
//! - its depth and motion vectors, which the title names in its upscaler
//!   dispatch and may write again before its present: [`dispatched`] copies
//!   them, in the title's list where the dispatch stands, into textures of
//!   ours;
//! - its camera, read from the title's viewport record at the same point
//!   (through what `apps/larp` set with [`set_camera_source`]);
//! - its final picture, which is what the title presents: [`present`].
//!
//! The title records a frame's dispatch, submits its lists and presents on
//! different threads, and it records the next frame while this one is still
//! to be presented; so what [`dispatched`] gathers waits by title list until
//! that list is submitted ([`submitted`], on the thread that also presents).
//!
//! At a present the frames between the last picture and this one are
//! generated on a list of ours and the first is shown at once; the others
//! and the title's own picture, kept in a texture of ours, are shown at
//! even steps of the title's frame time by a thread of ours ([`pacer`]).
//! The title's present call never waits for any of it.
//!
//! Where the title presents more planes than its picture (`crate::planes`:
//! its interface, of another size), frames are generated from the picture
//! alone, at its own size. The other planes are copied into textures of
//! ours at the present, since the title draws into its own again before
//! the last of the frame's pictures is shown, and every picture shown is
//! drawn over the window with those copies blended over it: the generated
//! ones carry the interface of the frame they lead up to, and no interface
//! goes through the generation.
//!
//! A count asked for is taken at the title's next present ([`switch`]),
//! the one point where nothing of ours is between two of its frames but
//! what still waits to be shown of the last, which every present catches
//! up with:
//!
//! - on: the presenting side ([`Presenting`]) is made there and the pacer
//!   started; inputs gathered before are let go, so the first frame
//!   generated to is one whose dispatch was copied after; the feature is
//!   made at the first frame with inputs;
//! - off: what waits of the last frame is caught up with, our lists are
//!   waited for, and the presenting side, the feature, our pictures and
//!   input copies are released; the title's presents go the plain way, as
//!   in a run that never had frame generation;
//! - from one count to another: the feature stays, since the count is
//!   given to it with each evaluation (`DLSSG.MultiFrameCount`), not at its
//!   making; our pictures are made again for the new count and its next
//!   evaluation starts anew (FAVELA: but for a change of dynamic frame
//!   generation's count, where the pictures are made for the most it
//!   may give and the evaluation goes on with its history);
//! - from one generator to the other: the other's feature is made at the
//!   next frame with inputs, and the one before goes once the lists that
//!   named it have run; the generation starts anew.
//!
//! A generator given up after failures ([`give_up`]) goes off at the next
//! present and stays off: a count asked of it later is not taken, and
//! [`offered`] says why; unless one is named, the other generates if it
//! can. A feature a generator refuses to make is not asked of it again
//! for the same picture, render size and flags; it steps aside meanwhile,
//! and the other does not take over.
//!
//! FAVELA: dynamic frame generation ([`ask`] with [`DYNAMIC`]) has the count
//! follow the title's frame rate, measured at its presents ([`dynamic`]):
//! the fewest generated (1 up to what the generator offers) that bring the
//! pictures shown to a target, the monitor's refresh or a rate asked for
//! ([`ask_target`]). A change of the count is taken at a present as any is.
//!
//! FAVELA (10/12): where the CPU time goes, per frame of the title, is on
//! the frame line ([`spans`]). Two ways of showing that keep the same
//! pictures at the same times, each off unless asked for, to be compared
//! in one build: the pacer showing without the presenting side's lock, the
//! first generated picture of a frame included ([`pacer_unlocked`],
//! `LARP_FG_PACER_UNLOCKED=1`); the swap chain and the lists that show our
//! pictures on a queue of their own (`crate::presentqueue`,
//! `LARP_FG_PRESENT_QUEUE=1`), the generation's lists still on the graphics
//! queue ([`Own`]).
//!
//! FAVELA (13/12): DLSS frame generation's evaluations on a queue of its own
//! (`LARP_FG_COMPUTE`, off unless set; [`fg_compute`]): the picture's copy
//! stays on the graphics queue, the evaluations go to a compute queue of
//! ours behind it, and the first generated picture is shown behind the
//! title's next graphics submission, so that the card makes it while the
//! title's next frame begins ([`after_title_graphics_submit`]).

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Once, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE, D3D12_COMMAND_LIST_TYPE_COMPUTE, D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC,
    D3D12_COMMAND_QUEUE_PRIORITY_HIGH, D3D12_COMMAND_QUEUE_PRIORITY_NORMAL, D3D12_FENCE_FLAG_NONE, D3D12_HEAP_FLAG_NONE, D3D12_HEAP_PROPERTIES,
    D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_DESC, D3D12_RESOURCE_DIMENSION_TEXTURE2D,
    D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_FLAG_NONE,
    D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_RENDER_TARGET,
    D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATES, ID3D12CommandAllocator, ID3D12CommandList,
    ID3D12CommandQueue, ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISwapChain3;
use windows::core::Interface;

use crate::dlss::{Map, Params, succeeded};
use crate::host::{Host, HostList, transition};
use crate::object::This;

mod dynamic;
mod pacertimer;
mod spans;

pub(crate) use spans::line as spans_line;
use spans::{Shower, Span, Step, Timed};

/// `NVSDK_NGX_Feature_FrameGeneration`.
const NGX_FEATURE_FRAME_GENERATION: i32 = 11;

/// The most frames generated to one of the title's (a 6x rate: NVIDIA's
/// multi frame generation on RTX 50 cards). What a card gives is what NGX
/// says (`DLSSG.MultiFrameCountMax`) or Streamline
/// (`numFramesToGenerateMax`), within this; 4x-capped cards say 3.
const MOST_GENERATED: u32 = 5;

/// The state our input copies are in between the lists that use them.
const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

/// The state our pictures (the kept frame and the generated ones) are in
/// between the lists that use them: the two they are shown from, a copy
/// where a picture has the window's size and nothing lies over it, a draw
/// where not.
const PICTURE_REST: D3D12_RESOURCE_STATES =
    D3D12_RESOURCE_STATES(D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0);

/// The state our copies of the planes over the picture are in between the
/// lists that use them: the one they are drawn from.
const OVER_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE;

/// Evaluations that fail in a row before a generator is given up for the
/// run.
const FAILURES_TO_GIVE_UP: u32 = 8;

/// The frames FSR generates to one of the title's: the one between two of
/// them (`frame-interpolation.md`).
const FSR_MOST: u32 = 1;

/// FAVELA: the count [`ask`] takes for dynamic frame generation: the count
/// follows the title's frame rate toward a target ([`ask_target`]).
///
/// (Until 5x and 6x it was 4 and NVIDIA's 5, which are now the counts of
/// 5x and 6x: the two are kept far from any count. The settings file keeps
/// its words, `dynamic` and `dynamic_nvidia`; a number 4 or 5 written there
/// still means them, `larp_hle::settings`.)
pub const DYNAMIC: u32 = 100;

/// FAVELA: the count [`ask`] takes for NVIDIA's own Dynamic Multi Frame
/// Generation (Streamline's `DLSSGMode::eDynamic`), which only the Streamline
/// backend reaches (`crate::slfg`, `frame_generation_backend = streamline`).
/// Without it, or where the driver or card has no eDynamic, it is [`DYNAMIC`]:
/// our own dynamic frame generation, said once in the log.
pub const DYNAMIC_NVIDIA: u32 = 101;

const _: () = assert!(DYNAMIC > MOST_GENERATED && DYNAMIC_NVIDIA > MOST_GENERATED, "a dynamic count is never a count");

/// FAVELA: whether `asked` is one of the two dynamic counts.
fn is_dynamic(asked: u32) -> bool {
    matches!(asked, DYNAMIC | DYNAMIC_NVIDIA)
}

/// FAVELA: what [`ask`] keeps of `count`: either dynamic as it is, else a
/// count of 0 to [`MOST_GENERATED`] (any other number, the most).
fn kept(count: u32) -> u32 {
    if is_dynamic(count) { count } else { count.min(MOST_GENERATED) }
}

/// FAVELA: the most a card's report gives (NGX's `DLSSG.MultiFrameCountMax`,
/// Streamline's `numFramesToGenerateMax`): one where it says none, and never
/// past [`MOST_GENERATED`].
pub(crate) fn card_most(reported: Option<u32>) -> u32 {
    reported.unwrap_or(1).clamp(1, MOST_GENERATED)
}

/// FAVELA: the count generated for a fixed count `asked` where the generator
/// gives at most `most`: the fewer; said once for each pair where the card
/// gives fewer than asked (`by` the generator, for the log).
pub(crate) fn within_most(asked: u32, most: u32, by: &str) -> u32 {
    if asked > most && most != 0 {
        static SAID: AtomicU64 = AtomicU64::new(0);
        let key = (u64::from(asked) << 32) | u64::from(most);
        if SAID.swap(key, Relaxed) != key {
            tracing::info!(
                asked = asked + 1,
                most = most + 1,
                "frame generation: asked {}x, the card gives at most {}x ({by}); {}x is used",
                asked + 1,
                most + 1,
                most + 1
            );
        }
    }
    asked.min(most)
}

/// What generates the frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generator {
    /// NVIDIA's, through NGX.
    Dlss,
    /// AMD's, through its FidelityFX runtime ([`crate::fsrfg`]).
    Fsr,
}

impl Generator {
    const BOTH: [Generator; 2] = [Generator::Dlss, Generator::Fsr];

    fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Generator::Dlss => "DLSS",
            Generator::Fsr => "FSR",
        }
    }
}

/// The count last given to [`ask`].
static ASKED: AtomicU32 = AtomicU32::new(0);

/// FAVELA: the target of dynamic frame generation last given to
/// [`ask_target`], in frames a second; 0 the monitor's refresh.
static ASKED_TARGET: AtomicU32 = AtomicU32::new(0);

/// FAVELA: dynamic frame generation's measure and count, and as of the
/// title's last present the count (0 before one), the target and the title's
/// rate (tenths of a frame a second; 0 not yet measured).
static DYNAMIC_STATE: Mutex<dynamic::Dynamic> = Mutex::new(dynamic::Dynamic::new());
static DYNAMIC_COUNT: AtomicU32 = AtomicU32::new(0);
static DYNAMIC_TARGET: AtomicU32 = AtomicU32::new(0);
static DYNAMIC_RATE: AtomicU32 = AtomicU32::new(0);

/// The generator last given to [`ask_generator`]: 1 DLSS, 2 FSR, 0 the
/// default.
static ASKED_GENERATOR: AtomicU32 = AtomicU32::new(0);

/// [`prepare`]'s findings by generator: the most frames it generates to one
/// of the title's, or why it is not there.
static OFFERED: [OnceLock<Result<u32, String>>; 2] = [OnceLock::new(), OnceLock::new()];

/// The versions of FSR frame generation AMD's runtime offers on the card,
/// newest first; and the one it runs for the last context made.
static FSR_VERSIONS: OnceLock<Vec<String>> = OnceLock::new();
static FSR_RUNS: Mutex<Option<String>> = Mutex::new(None);

/// Why a generator was given up for the run, once it was.
static GAVE_UP: [OnceLock<String>; 2] = [OnceLock::new(), OnceLock::new()];

/// Frame generation does without [`prepare`] only where the layer does not
/// answer the title's upscaler.
const NO_UPSCALER: &str =
    "the layer does not answer the title's upscaler, and the frame's depth and motion vectors come from its dispatch";

const NO_CAMERA_HOOK: &str = "no hook for this build (the title's viewport records): no camera";

/// Why `generator` has no answer of [`prepare`]'s: the layer does not answer
/// the title's upscaler. Where that is because the generator's own runtime
/// is not there (no DLSS or FSR runtime found), that is what is said: it is
/// what the user can mend. (Ported from larpcity/larp f2d29fe, #4191.)
fn not_prepared(generator: Generator) -> String {
    let upscaler = match generator {
        Generator::Dlss => crate::dlss::DLSS,
        Generator::Fsr => crate::dlss::FSR,
    };
    no_upscaler(crate::dlss::why_missing(upscaler))
}

/// [`not_prepared`]'s words, by why the generator's runtime is not there.
fn no_upscaler(runtime: Option<&str>) -> String {
    match runtime {
        Some(why) => format!("its runtime is not there ({why}), so the layer does not answer the title's upscaler"),
        None => NO_UPSCALER.to_owned(),
    }
}

/// `generator` can generate in this run.
fn can(generator: Generator) -> bool {
    GAVE_UP[generator.index()].get().is_none() && matches!(OFFERED[generator.index()].get(), Some(Ok(_)))
}

/// The most frames `generator` can generate to one of the title's, or why
/// it cannot in this run.
fn offered_by(generator: Generator) -> Result<u32, String> {
    if let Some(why) = GAVE_UP[generator.index()].get() {
        return Err(format!("given up for the rest of the run: {why}"));
    }
    OFFERED[generator.index()].get().cloned().unwrap_or_else(|| Err(not_prepared(generator)))
}

/// The generator [`ask_generator`] named; unless it named one, DLSS where it
/// can generate, else FSR where it can.
fn chosen() -> Generator {
    match ASKED_GENERATOR.load(Relaxed) {
        1 => Generator::Dlss,
        2 => Generator::Fsr,
        _ if !can(Generator::Dlss) && can(Generator::Fsr) => Generator::Fsr,
        _ => Generator::Dlss,
    }
}

/// The generator that generates when frames are asked for, and the most
/// frames it can generate to one of the title's (DLSS 1 to 5, as the card
/// says, FSR 1); or
/// why there is no frame generation in this run (no upscaler of the
/// layer's, no camera hook, an old driver, no AMD runtime, given up after
/// failures, ...).
pub fn offered() -> Result<(Generator, u32), String> {
    let generator = chosen();
    offered_by(generator).map(|most| (generator, most)).map_err(|why| {
        if ASKED_GENERATOR.load(Relaxed) == 0 {
            let fsr = offered_by(Generator::Fsr).err().unwrap_or_default();
            format!("DLSS: {why}; FSR: {fsr}")
        } else {
            format!("{}: {why}", generator.name())
        }
    })
}

/// Asks for `count` frames generated to each of the title's (0: off), from
/// any thread at any time; taken at the title's next present. What will be
/// generated: `count` within what [`offered`] says, 0 where it offers none.
///
/// FAVELA: [`DYNAMIC`] asks for dynamic frame generation: from 1 to what the
/// generator offers, following the title's frame rate toward the target
/// [`ask_target`] gives; its measure starts anew each time it is asked for
/// after another count.
pub fn ask(count: u32) -> u32 {
    let count = kept(count);
    if !is_dynamic(ASKED.swap(count, Relaxed)) && is_dynamic(count) {
        // From the count in use (none: 1 until measured), not down to 1 for
        // the first second and back.
        let in_use = generated_each();
        *held(&DYNAMIC_STATE) = dynamic::Dynamic::starting(in_use);
        DYNAMIC_COUNT.store(in_use, Relaxed);
        DYNAMIC_RATE.store(0, Relaxed);
        // The monitor's refresh asked again now, not at the asking thread's next turn.
        if let Some(asker) = MONITOR_ASKER.get() {
            asker.unpark();
        }
    }
    wanted().1
}

/// FAVELA: asks for the target of dynamic frame generation, in frames a
/// second (30 to 1000; 0: the refresh of the monitor the window is on, 60
/// where it is not known), from any thread at any time. Nothing changes
/// unless dynamic frame generation is asked for ([`DYNAMIC`]).
pub fn ask_target(fps: u32) {
    let fps = if fps == 0 { 0 } else { dynamic::target(fps, None) as u32 };
    ASKED_TARGET.store(fps, Relaxed);
}

/// FAVELA: whether dynamic frame generation is asked for (ours or NVIDIA's,
/// [`DYNAMIC_NVIDIA`], which is ours wherever Streamline does not give it).
pub fn dynamic_asked() -> bool {
    is_dynamic(ASKED.load(Relaxed))
}

/// FAVELA: for the settings menu, how the target of dynamic frame generation
/// stands: that it waits for dynamic frame generation, or the target now.
pub fn target_status() -> String {
    if !dynamic_asked() {
        return larp_core::i18n::text("status.fg_target_needs_dynamic").to_owned();
    }
    match DYNAMIC_TARGET.load(Relaxed) {
        0 => String::new(),
        target => larp_core::i18n::format("status.fg_target_now", &[&target]),
    }
}

/// Asks for a generator (1 DLSS, 2 FSR; `None`: the default, DLSS where it
/// can generate, else FSR), from any thread at any time; taken at the
/// title's next present. FAVELA (14/12): 3 is Intel XeSS Frame Generation,
/// a backend of its own taken at the start (`crate::xefg::ask_generator`):
/// until Intel's swap chain presents, ours runs as with the default.
pub fn ask_generator(which: Option<u32>) {
    crate::xefg::ask_generator(which == Some(XESS_GENERATOR));
    ASKED_GENERATOR.store(
        match which {
            Some(n @ (1 | 2)) => n,
            _ => 0,
        },
        Relaxed,
    );
}

/// FAVELA (14/12): the generator number of Intel XeSS Frame Generation
/// (`frame_generator = xess`).
pub const XESS_GENERATOR: u32 = 3;

/// FAVELA: the generator [`ask_generator`] named, if it named one (for
/// `crate::slfg`'s status: FSR's does not run with Streamline).
pub(crate) fn generator_asked() -> Option<Generator> {
    match ASKED_GENERATOR.load(Relaxed) {
        1 => Some(Generator::Dlss),
        2 => Some(Generator::Fsr),
        _ => None,
    }
}

/// For the settings menu: how frame generation stands against what was
/// asked for, and which generator generates; empty while none is asked for.
pub fn status() -> String {
    let asked = asked();
    if asked == 0 {
        return String::new();
    }
    // FAVELA: the Streamline backend, when this run took it (`crate::slfg`).
    if let Some(said) = crate::slfg::status() {
        return said;
    }
    // FAVELA (14/12): XeSS-FG's swap chain, while it presents (`crate::xefg`).
    if let Some(said) = crate::xefg::status() {
        return said;
    }
    // FAVELA (14/12): the generator XeSS without Intel's swap chain in this
    // run: why, or that it comes at the next start.
    if crate::xefg::generator_xess() {
        return crate::xefg::generator_status();
    }
    let (generator, most) = match offered() {
        Ok(found) => found,
        Err(why) => return larp_core::i18n::format("status.not_there", &[&why]),
    };
    // The layer's upscaler, whose dispatch gives the inputs: as the title
    // was last told, without fixing what it is told first.
    if !crate::dlss::on() {
        return larp_core::i18n::text("status.fg_needs_upscaler").to_owned();
    }
    let count = count_asked().min(most);
    let mut said = if (running(), generated_each()) != (Some(generator), count) {
        larp_core::i18n::format("status.fg_next_present", &[&generator.name()])
    } else {
        match generator {
            Generator::Dlss => larp_core::i18n::format("status.fg_dlss_active", &[&count, &(count + 1)]),
            Generator::Fsr => larp_core::i18n::format("status.fg_fsr_active", &[&count, &(count + 1), &fsr_version()]),
        }
    };
    if is_dynamic(asked) {
        let rate = DYNAMIC_RATE.load(Relaxed);
        said.push(' ');
        said.push_str(&larp_core::i18n::format(
            "status.fg_dynamic",
            &[&DYNAMIC_TARGET.load(Relaxed), &if rate == 0 { "?".to_owned() } else { format!("{:.0}", f64::from(rate) / 10.0) }],
        ));
    } else if asked > most {
        said.push(' ');
        said.push_str(&larp_core::i18n::format("status.fg_most", &[&(most + 1)]));
    }
    // FAVELA: NVIDIA's own dynamic without Streamline in this run: ours.
    if asked == DYNAMIC_NVIDIA {
        said.push(' ');
        said.push_str(larp_core::i18n::text("status.fg_nvidia_is_ours"));
    }
    said
}

/// The version of FSR frame generation that runs: the one AMD's runtime
/// named for the last context made, else the newest it offers, which it
/// makes unless told otherwise.
fn fsr_version() -> String {
    held(&FSR_RUNS).clone().unwrap_or_else(|| {
        FSR_VERSIONS.get().and_then(|v| v.first()).map_or_else(|| "?".to_owned(), |v| format!("{v} (offered)"))
    })
}

/// What was asked for.
fn asked() -> u32 {
    ASKED.load(Relaxed)
}

/// Whether frame generation is asked for at all, as the settings read at
/// startup left it: for what is sized before the device is known (the
/// title's 4K interface plane, `apps/larp` hooks' `ui_plane_4k`). After
/// skuza-oss/vodka#1402 (vht24531, bdd815f), GPL-3.0.
pub fn requested() -> bool {
    asked() != 0
}

/// The count asked for: dynamic frame generation's as of the title's last
/// present (1 before its first), else [`asked`].
fn count_asked() -> u32 {
    match asked() {
        DYNAMIC | DYNAMIC_NVIDIA => DYNAMIC_COUNT.load(Relaxed).max(1),
        asked => asked,
    }
}

/// FAVELA: dynamic frame generation at a present of the title's: the
/// measure of its rate, and the count it gives. Nothing here waits on
/// Windows or the driver: the monitor's refresh is asked on a thread of its
/// own ([`monitor_hz`]).
fn follow() {
    // (as `wanted` asks, without `offered`'s text of why not at every present)
    let generator = chosen();
    let most = match OFFERED[generator.index()].get() {
        Some(Ok(most)) if can(generator) => *most,
        _ => return,
    };
    follow_with(most, generator.name());
}

/// [`follow`] for a generator that offers `most` frames to each of the
/// title's and is called `name` in the log.
fn follow_with(most: u32, name: &str) {
    let fps = ASKED_TARGET.load(Relaxed);
    let hz = monitor_hz();
    let target = dynamic::target(fps, hz);
    if dynamic::held_to_monitor(fps, hz) {
        // Said once for each asked target and refresh it is held to.
        static SAID: AtomicU64 = AtomicU64::new(0);
        let key = (u64::from(fps) << 32) | u64::from(target.round() as u32);
        if SAID.swap(key, Relaxed) != key {
            tracing::info!(
                asked = fps,
                hz = format!("{:.0}", target),
                "frame generation (dynamic): the target asked for, {fps} fps, is past the monitor's refresh; held to \
                 {target:.0} fps (pictures past it would tear or be let go, and take the card's time from the title)"
            );
        }
    }
    let mut state = held(&DYNAMIC_STATE);
    let change = state.presented(Instant::now(), target, most);
    DYNAMIC_COUNT.store(state.count().min(most.max(1)), Relaxed);
    DYNAMIC_TARGET.store(target.round() as u32, Relaxed);
    DYNAMIC_RATE.store(state.rate().map_or(0, |r| (r * 10.0).round().max(1.0) as u32), Relaxed);
    drop(state);
    if let Some(c) = change {
        tracing::info!(
            title_fps = format!("{:.1}", c.rate),
            target = format!("{:.0}", c.target),
            from = c.from,
            to = c.to,
            "frame generation (dynamic): the title at {:.1} fps, target {:.0} fps ({}): {} generated to each frame \
             ({}x, {:.0} fps shown) by {}",
            c.rate,
            c.target,
            match (fps, dynamic::held_to_monitor(fps, hz)) {
                (0, _) => "the monitor's refresh",
                (_, true) => "asked, held to the monitor's refresh",
                _ => "asked",
            },
            c.to,
            c.to + 1,
            c.rate * f64::from(c.to + 1),
            name
        );
    }
}

/// FAVELA: the refresh rate of the monitor the title's window is on, as last
/// asked; 0 not known.
static MONITOR_HZ: AtomicU32 = AtomicU32::new(0);

/// FAVELA: the thread that asks it, woken when dynamic frame generation is
/// asked for.
static MONITOR_ASKER: OnceLock<std::thread::Thread> = OnceLock::new();

/// FAVELA: the refresh rate of the monitor the title's window is on, as the
/// thread that asks it last found (`None`: not known, or not asked yet). That
/// thread starts at the first call and asks every few seconds while dynamic
/// frame generation is asked for (the window may move to another monitor),
/// and sooner while it is not known; the title's present only reads.
fn monitor_hz() -> Option<f64> {
    static ASKER: Once = Once::new();
    ASKER.call_once(|| {
        if let Ok(asker) = std::thread::Builder::new().name("larp-monitor-hz".into()).spawn(ask_monitor_hz) {
            let _ = MONITOR_ASKER.set(asker.thread().clone());
        }
    });
    match MONITOR_HZ.load(Relaxed) {
        0 => None,
        hz => Some(f64::from(hz)),
    }
}

/// The thread of [`monitor_hz`]: asks the refresh rate of the monitor the
/// title's window is on ([`crate::host::shown_monitor_hz`]); said in the log
/// when found and again when it changes, and once where it is not known.
fn ask_monitor_hz() {
    let mut said: Option<Option<u32>> = None;
    loop {
        let hz = if dynamic_asked() {
            let hz = crate::host::shown_monitor_hz().map(|hz| hz.round() as u32).filter(|hz| *hz > 1);
            MONITOR_HZ.store(hz.unwrap_or(0), Relaxed);
            if said != Some(hz) {
                match hz {
                    Some(hz) => tracing::info!(hz, "frame generation (dynamic): the monitor refreshes at {hz} Hz"),
                    None if said.is_none() => tracing::info!(
                        "frame generation (dynamic): the monitor's refresh is not known (yet); the target is {} fps \
                         until it is",
                        dynamic::TARGET_UNKNOWN
                    ),
                    None => {}
                }
                said = Some(hz);
            }
            hz
        } else {
            None
        };
        std::thread::park_timeout(if dynamic_asked() && hz.is_none() { Duration::from_millis(500) } else { Duration::from_secs(5) });
    }
}

/// The generator asked for, and the count asked for within what it offers.
fn wanted() -> (Generator, u32) {
    let generator = chosen();
    match OFFERED[generator.index()].get() {
        // (a fixed count past the card's most: said once, the most used)
        Some(Ok(most)) if can(generator) && !dynamic_asked() => (generator, within_most(asked(), *most, generator.name())),
        Some(Ok(most)) if can(generator) => (generator, count_asked().min(*most)),
        _ => (generator, 0),
    }
}

/// The frames generated to each of the title's as of its last present (0:
/// off), and the generator (its index and one; 0: off); changed only by
/// [`switch`], under the lock of [`PRESENTING`], which holds a presenting
/// side exactly while they are not 0.
static GENERATED_EACH: AtomicU32 = AtomicU32::new(0);
static RUNNING: AtomicU32 = AtomicU32::new(0);

/// The frames generated to each of the title's now (0: off).
pub fn generated_each() -> u32 {
    GENERATED_EACH.load(Relaxed)
}

/// The generator that generates now.
pub fn running() -> Option<Generator> {
    Generator::BOTH.into_iter().find(|g| g.index() as u32 + 1 == RUNNING.load(Relaxed))
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `LARP_FG_CAMERA` (FAVELA, port of larp-more-better v0.8.1 82a3657a's "Synced (GPU)",
/// GPL-3.0): whose camera frame generation through a proxy (Streamline, XeSS-FG) is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FgCamera {
    /// The one the title's processor side has at the dispatch, as ever.
    Title,
    /// As `Title`, and how far it is from the card's is counted (a measure alone).
    Watch,
    /// The one in the constants of the frame's own reflection resolve, where the frame's
    /// dispatch proves it (its jitter, field of view and shape); else the title's.
    Synced,
}

fn fg_camera_named(word: Option<&str>) -> Result<FgCamera, String> {
    match word.map(|w| w.trim().to_ascii_lowercase()).as_deref() {
        None | Some("" | "title" | "real" | "0" | "off" | "false" | "no") => Ok(FgCamera::Title),
        Some("watch") => Ok(FgCamera::Watch),
        Some("synced" | "gpu" | "1" | "on" | "true" | "yes") => Ok(FgCamera::Synced),
        Some(other) => Err(other.to_owned()),
    }
}

fn fg_camera() -> FgCamera {
    static ASKED: OnceLock<FgCamera> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = fg_camera_named(std::env::var("LARP_FG_CAMERA").ok().as_deref()).unwrap_or_else(|word| {
            tracing::warn!(target: "larp_gpu::host", word, "LARP_FG_CAMERA is title, watch or synced: title");
            FgCamera::Title
        });
        if asked != FgCamera::Title {
            tracing::info!(target: "larp_gpu::host", ?asked, "frame generation: the camera of the card's own frame is read (LARP_FG_CAMERA)");
        }
        asked
    })
}

/// Whether the reflection resolve's constants are to be shown to [`note_card_camera`].
pub(crate) fn wants_card_camera() -> bool {
    fg_camera() != FgCamera::Title && proxy_wants_inputs()
}

/// A camera out of the constants of the title's reflection resolve, `CardCamera::WORDS` words.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CardCamera {
    /// The frame it was recorded in.
    frame: u64,
    /// Rows right, up, back and place in the world, as [`Camera::matrix`].
    matrix: [[f32; 4]; 4],
    /// The projection's two scales, and its jitter in clip space.
    scale: [f32; 2],
    jitter: [f32; 2],
}

impl CardCamera {
    /// A rotation at word 0 and its inverse at 32, the projection at 16 (its jitter at 24 and
    /// 25) and the eye at 48; none where the words are not that.
    fn of_constants(words: &[u32], frame: u64) -> Option<CardCamera> {
        let view = crate::rr::View::of_constants(words)?;
        let w = |i: usize| f32::from_bits(words[i]);
        let jitter = [w(24), w(25)];
        // (The camera looks down its negative third axis.)
        if w(27) != -1.0 || w(31) != 0.0 || view.scale.contains(&0.0) || !jitter.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut matrix = view.view_to_world;
        matrix[3] = [view.position[0], view.position[1], view.position[2], 1.0];
        Some(CardCamera { frame, matrix, scale: view.scale, jitter })
    }

    /// The camera as the frame's dispatch has it, where the dispatch is this camera's: the
    /// same jitter in pixels (it is another at every frame), field of view and shape.
    fn of_dispatch(&self, d: &DispatchLens) -> Option<Camera> {
        let near = |a: f32, b: f32, by: f32| (a - b).abs() <= by;
        let jitter = [self.jitter[0] * d.render[0] as f32 * -0.5, self.jitter[1] * d.render[1] as f32 * 0.5];
        let aspect = self.scale[1] / self.scale[0];
        let shape = d.render[0] as f32 / d.render[1] as f32;
        let fov = 2.0 * (1.0 / self.scale[1]).atan();
        // (The render size is rounded to whole pixels: 2224 x 1248 is not quite 16:9.)
        if !(near(jitter[0], d.jitter[0], 0.015) && near(jitter[1], d.jitter[1], 0.015) && near(aspect, shape, 0.03 * shape) && near(fov, d.fov, 1e-3 * d.fov)) {
            return None;
        }
        Some(Camera {
            matrix: self.matrix,
            near: d.planes[0].min(d.planes[1]),
            far: d.planes[0].max(d.planes[1]),
            fov_degrees: d.fov.to_degrees(),
            aspect,
        })
    }
}

/// What of the title's upscaler dispatch says which camera it is of.
struct DispatchLens {
    render: [u32; 2],
    jitter: [f32; 2],
    planes: [f32; 2],
    fov: f32,
}

/// The cameras of the last resolves recorded, the latest last.
static CARD_CAMERAS: Mutex<Vec<CardCamera>> = Mutex::new(Vec::new());
const CARD_CAMERAS_KEPT: usize = 8;

/// The words [`note_card_camera`] takes.
pub(crate) const CARD_CAMERA_WORDS: usize = 51;

/// The constants of a dispatch of the title's reflection resolve about to be recorded.
pub(crate) fn note_card_camera(words: &[u32]) {
    let Some(camera) = CardCamera::of_constants(words, crate::frame::current()) else { return };
    let mut kept = held(&CARD_CAMERAS);
    if kept.len() == CARD_CAMERAS_KEPT {
        kept.remove(0);
    }
    kept.push(camera);
}

/// The camera of `kept` that the dispatch `d` of frame `frame` is of, if one alone is.
fn card_camera(kept: &[CardCamera], frame: u64, d: &DispatchLens) -> Option<Camera> {
    let mut of_it = kept.iter().filter(|c| c.frame.abs_diff(frame) <= 1).filter_map(|c| c.of_dispatch(d));
    let first = of_it.next()?;
    // (Several resolves of one frame have one camera.)
    of_it.all(|c| c.matrix == first.matrix).then_some(first)
}

/// How far the title's camera is from the card's: the turn between their forward axes in
/// degrees, and the way between their places.
fn camera_apart(title: &Camera, card: &Camera) -> (f32, f32) {
    let row = |c: &Camera, i: usize| [c.matrix[i][0], c.matrix[i][1], c.matrix[i][2]];
    let apart = |i: usize| {
        let (a, b) = (row(title, i), row(card, i));
        (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
    };
    // (The chord between two axes of length one.)
    ((2.0 * (apart(2) / 2.0).min(1.0).asin()).to_degrees(), apart(3))
}

/// The proof: frames whose card camera was found and not, and of those found how many had
/// another camera on the title's side, and by how much at most. Said at 1 and every 600.
fn count_card_camera(title: Option<&Camera>, card: Option<&Camera>) {
    #[derive(Default)]
    struct Count {
        found: u64,
        missed: u64,
        apart: u64,
        most: (f32, f32),
    }
    static COUNT: Mutex<Option<Count>> = Mutex::new(None);
    let mut slot = held(&COUNT);
    let n = slot.get_or_insert_with(Count::default);
    match card {
        Some(card) => {
            n.found += 1;
            if let Some(title) = title {
                let (turn, way) = camera_apart(title, card);
                n.apart += u64::from(turn > 0.01 || way > 0.005);
                n.most = (n.most.0.max(turn), n.most.1.max(way));
            }
        }
        None => n.missed += 1,
    }
    let all = n.found + n.missed;
    if all == 1 || all.is_multiple_of(600) {
        tracing::info!(
            target: "larp_gpu::host",
            found = n.found,
            missed = n.missed,
            title_apart = n.apart,
            most_degrees = n.most.0,
            most_way = n.most.1,
            "frame generation: the card's own camera of the frame (LARP_FG_CAMERA), and how often the title's side had another"
        );
    }
}

/// The title's camera for the frame it is drawing: its camera matrix (rows
/// right, up, back and position in the world; a point of the camera's
/// space times the matrix is the point in the world) and its projection's
/// near and far distance, vertical field of view in degrees and aspect.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub matrix: [[f32; 4]; 4],
    pub near: f32,
    pub far: f32,
    pub fov_degrees: f32,
    pub aspect: f32,
}

static CAMERA_SOURCE: OnceLock<fn() -> Option<Camera>> = OnceLock::new();

/// Sets what reads the title's camera on the thread that records its
/// upscaler dispatch. Without one no frame is generated.
pub fn set_camera_source(source: fn() -> Option<Camera>) {
    let _ = CAMERA_SOURCE.set(source);
}

/// Asks each generator whether it is there, and keeps the answers for
/// [`offered`]: NGX, once [`crate::dlss::prepare`] made it ready, and AMD's
/// runtime, once [`crate::ffx::prepare`] loaded it. The lines to print:
/// each generator's answer, and what frame generation starts with.
pub fn prepare() -> Vec<String> {
    let mut lines = Vec::new();
    for generator in Generator::BOTH {
        let found = OFFERED[generator.index()]
            .get_or_init(|| match generator {
                Generator::Dlss => available_dlss(),
                Generator::Fsr => available_fsr(),
            })
            .clone();
        let name = generator.name();
        lines.push(match found {
            Ok(most) => format!(
                "frame generation by {name} available: at most {most} generated to each frame of the title ({}x){}",
                most + 1,
                match generator {
                    Generator::Dlss => String::new(),
                    Generator::Fsr => format!("; versions {}", FSR_VERSIONS.get().map_or(String::new(), |v| v.join(", "))),
                }
            ),
            Err(why) => format!("frame generation by {name} not there: {why}"),
        });
    }
    let ((generator, start), asked) = (wanted(), asked());
    let name = generator.name();
    lines.push(format!(
        "frame generation {}; changed in the layer's menu, made at the first present it is on for",
        match start {
            0 => "off at the start".to_owned(),
            _ if is_dynamic(asked) => format!(
                "by {name} at the start, dynamic: from 1 to {} generated to each frame toward the target",
                OFFERED[generator.index()].get().and_then(|o| o.as_ref().ok()).copied().unwrap_or(1)
            ),
            n if n < asked => format!("by {name} at the start, {n} generated to each frame ({}x; asked {}x)", n + 1, asked + 1),
            n => format!("by {name} at the start, {n} generated to each frame ({}x)", n + 1),
        },
    ));
    lines
}

/// The most frames NGX's feature generates to one of the title's, or why
/// it is not there.
fn available_dlss() -> Result<u32, String> {
    let ngx = crate::dlss::ngx().ok_or("NGX is not ready (DLSS's line says why)")?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let _held = crate::dlss::lock();
    let mut caps = std::ptr::null_mut();
    // SAFETY: the core's export; it writes the map's pointer.
    let result = unsafe { (ngx.capability)(&mut caps) };
    if !succeeded(result) || caps.is_null() {
        return Err(format!("NGX gave no capability parameters ({result:#x})"));
    }
    let map = Map { params: caps, layout: ngx.layout };
    let available = map.get_i32(c"FrameGeneration.Available");
    let old_driver = map.get_i32(c"FrameGeneration.NeedsUpdatedDriver");
    let init_result = map.get_i32(c"FrameGeneration.FeatureInitResult");
    let driver = (map.get_u32(c"FrameGeneration.MinDriverVersionMajor"), map.get_u32(c"FrameGeneration.MinDriverVersionMinor"));
    let most = map.get_u32(c"DLSSG.MultiFrameCountMax");
    // SAFETY: a map from the capability call, which the caller destroys.
    unsafe { (ngx.destroy)(caps) };
    if old_driver.is_some_and(|v| v != 0) {
        return Err(format!("frame generation needs a newer driver (at least {:?}.{:?})", driver.0, driver.1));
    }
    if available != Some(1) {
        return Err(format!(
            "frame generation is not available (FrameGeneration.Available {available:?}, FeatureInitResult \
             {init_result:?}; the model nvngx_dlssg.dll is looked for in LARP_DLSS_FG_PATH, else LARP_DLSS_PATH)"
        ));
    }
    Ok(card_most(most))
}

/// The most frames FSR generates to one of the title's, or why it is not
/// there: AMD's runtime, and a version of its frame generation for the card.
fn available_fsr() -> Result<u32, String> {
    crate::ffx::prepare().map_err(|why| format!("AMD's FidelityFX runtime is not there: {why}"))?;
    if CAMERA_SOURCE.get().is_none() {
        return Err(NO_CAMERA_HOOK.to_owned());
    }
    let versions: Vec<String> = crate::ffx::versions(crate::ffx::CREATE_FRAMEGENERATION).into_iter().map(|(_, name)| name).collect();
    if versions.is_empty() {
        return Err("AMD's FidelityFX runtime offers no frame generation on this card".to_owned());
    }
    let _ = FSR_VERSIONS.set(versions);
    Ok(FSR_MOST)
}

/// What the layer's answer to the title's upscaler dispatch (DLSS's or
/// FSR's) knows of the frame.
pub(crate) struct Dispatched {
    /// The title's depth and motion vector textures.
    pub depth: This,
    pub vectors: This,
    pub render: [u32; 2],
    pub upscale: [u32; 2],
    pub vectors_scale: [f32; 2],
    /// As passed to the upscaler, in render pixels.
    pub jitter: [f32; 2],
    pub reset: bool,
    /// The two plane distances of the description (the title swaps them
    /// when its depth is inverted) and its vertical field of view, radians.
    pub planes: [f32; 2],
    pub fov: f32,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
    pub vectors_at_output: bool,
}

/// Our copies of a frame's depth and motion vectors. Whoever names them in
/// a list holds a share until the list has run.
struct InputCopies {
    depth: ID3D12Resource,
    vectors: ID3D12Resource,
    /// Width, height and format of the title's two textures.
    made_for: [(u64, u32, i32); 2],
}

/// A frame's inputs, from its dispatch to its present.
struct Inputs {
    copies: Arc<InputCopies>,
    render: [u32; 2],
    /// The part of the motion vector texture the frame uses.
    vectors_size: [u32; 2],
    vectors_scale: [f32; 2],
    jitter: [f32; 2],
    reset: bool,
    planes: [f32; 2],
    fov: f32,
    depth_inverted: bool,
    vectors_jittered: bool,
    vectors_at_output: bool,
    camera: Option<Camera>,
    /// `LARP_FG_CAMERA=synced`: the camera of the card's own frame.
    card_camera: Option<Camera>,
}

static COPIES: Mutex<Option<Arc<InputCopies>>> = Mutex::new(None);

/// Inputs by the title list their dispatch was recorded into, until that
/// list is submitted; and whether there are any. `None`: the upscale or the
/// input copy failed on that list (ilovetoscam, skuza-oss/vodka #1143, in
/// v0.7.1 0585b408): its submission must not leave an earlier dispatch's
/// inputs to the present.
static PENDING: Mutex<Vec<(usize, Option<Inputs>)>> = Mutex::new(Vec::new());
static PENDING_ANY: AtomicBool = AtomicBool::new(false);

/// The last submitted dispatch, until a present takes it. `Some(None)` is an
/// explicit miss: a recovery before that same present cannot reuse pre-miss
/// history (VODKA #1143).
static SUBMITTED: Mutex<Option<Option<Inputs>>> = Mutex::new(None);

/// The inputs of the dispatch last submitted, taken (none after a miss).
fn take_submitted() -> Option<Inputs> {
    held(&SUBMITTED).take().flatten()
}

/// `previous`: the entry before (`None`: no earlier dispatch). A failed copy, like an
/// explicit cut, breaks continuity even if a later dispatch supplies usable resources: the
/// next inputs are then a reset (VODKA #1143).
fn carry_reset<T>(previous: Option<&mut Option<T>>, next: &mut Option<T>, reset: impl Fn(&mut T) -> &mut bool) {
    if let (Some(prior), Some(input)) = (previous, next) {
        *reset(input) |= prior.as_mut().is_none_or(|earlier| *reset(earlier));
    }
}

// Since the last report.
/// By generator ([`Generator::index`]).
static GENERATED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static PRESENTED: AtomicU64 = AtomicU64::new(0);
static TITLE_FRAMES: AtomicU64 = AtomicU64::new(0);
/// By generator.
static FAILED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static NO_INPUTS: AtomicU64 = AtomicU64::new(0);
static NO_CAMERA: AtomicU64 = AtomicU64::new(0);
static STEPPED_ASIDE: AtomicU64 = AtomicU64::new(0);
static RESETS: AtomicU64 = AtomicU64::new(0);
/// Frames that came as far as our pictures ([`Room`]'s clock).
static TITLE_FRAMES_SEEN: AtomicU64 = AtomicU64::new(0);
static LATE: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);
static UNSUBMITTED: AtomicU64 = AtomicU64::new(0);
/// Since the start; by generator.
static FEATURES: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static COPIES_MADE: AtomicU64 = AtomicU64::new(0);

fn describe(texture: &ID3D12Resource) -> (D3D12_RESOURCE_DESC, (u64, u32, i32)) {
    // SAFETY: a live resource.
    let desc = unsafe { texture.GetDesc() };
    (desc, (desc.Width, desc.Height, desc.Format.0))
}

/// A texture of ours like `desc`, in `state`.
pub(crate) fn texture(desc: &D3D12_RESOURCE_DESC, state: D3D12_RESOURCE_STATES) -> Option<ID3D12Resource> {
    let host = crate::host::host()?;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    match unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made) } {
        Ok(()) => made.inspect(|t| {
            crate::hostmem::committed(crate::hostmem::Pool::FrameGen, &heap, t);
            crate::residency::set_resource(&host.device, t, crate::residency::Priority::Critical);
        }),
        Err(e) => {
            if e.code() == windows::Win32::Foundation::E_OUTOFMEMORY {
                NO_ROOM.set(true);
            }
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    error = %e,
                    width = desc.Width,
                    height = desc.Height,
                    format = desc.Format.0,
                    "frame generation: a texture of ours could not be made (said once)"
                );
            }
            None
        }
    }
}

thread_local! {
    /// A [`texture`] this thread asked for was refused for want of video memory.
    static NO_ROOM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The title's frames presented as they are after the card had no room for
/// our pictures, before they are asked for again; and how often in a row
/// that is done before frame generation gives up for the run.
const ROOM_PAUSE: u64 = 30;
const ROOM_TRIES: u32 = 20;

/// `LARP_FG_ROOM_RETRY` (on; `0`: the first refusal ends frame generation
/// for the run, as it did). From PengVIn (patch 6ec0689 by kot;
/// GPL-3.0-or-later), whose pause this is; the limit is ours. Read once.
fn room_retry() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::asked("LARP_FG_ROOM_RETRY") != Some(false))
}

/// The waits for room on the card for our pictures.
#[derive(Default)]
struct Room {
    /// Not asked for again before this frame of the title's.
    until: u64,
    /// The refusals since the pictures were last made.
    refused: u32,
}

impl Room {
    fn waits(&self, frame: u64) -> bool {
        frame < self.until
    }

    /// The card had no room at `frame`: whether to ask again later.
    fn refused(&mut self, frame: u64) -> bool {
        self.refused += 1;
        self.until = frame + ROOM_PAUSE;
        self.refused <= ROOM_TRIES
    }

    /// The pictures are there: how many refusals came before them.
    fn made(&mut self) -> u32 {
        std::mem::take(self).refused
    }
}

#[cfg(test)]
mod room_tests {
    use super::{ROOM_PAUSE, ROOM_TRIES, Room};

    #[test]
    fn a_moment_without_room_is_waited_out() {
        let mut room = Room::default();
        assert!(!room.waits(0) && room.refused(100));
        assert!(room.waits(100) && room.waits(100 + ROOM_PAUSE - 1) && !room.waits(100 + ROOM_PAUSE));
        assert!(room.refused(100 + ROOM_PAUSE));
        assert_eq!((room.made(), room.made()), (2, 0));
        assert!(!room.waits(100 + ROOM_PAUSE + 1));
    }

    #[test]
    fn a_card_that_stays_full_is_not_asked_for_ever() {
        let mut room = Room::default();
        // Asked for again so often, and no more after the one that gives up.
        let mut asked_again = 0;
        for frame in 0..10_000 {
            if room.waits(frame) {
                continue;
            }
            if !room.refused(frame) {
                break;
            }
            asked_again += 1;
        }
        assert_eq!(asked_again, ROOM_TRIES);
        // Room in between begins the count again.
        room.made();
        assert!(room.refused(20_000));
    }
}

/// Our copies for a depth and a motion vector texture of the title: the
/// ones there are if they fit, else new ones.
fn input_copies(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut slot = held(&COPIES);
    if let Some(copies) = slot.as_ref().filter(|c| c.made_for == [depth_key, vectors_key]) {
        return Some(copies.clone());
    }
    let made = Arc::new(make_copies(depth_desc, vectors_desc, [depth_key, vectors_key])?);
    *slot = Some(made.clone());
    Some(made)
}

/// FAVELA: Streamline's copies where the title's dispatch is on a compute
/// list (the host's compute queue): a ring of pairs, so the next frame's copy
/// never writes the pair DLSS-G may still read on another queue
/// (Streamline's `DLSSGState`: inputs changed on a queue that is not the
/// present's). A pair is free again when only the ring holds it: the list
/// that wrote it ran, and `crate::slfg` let go of the tags of it.
static RING: Mutex<Vec<Arc<InputCopies>>> = Mutex::new(Vec::new());
/// At most this many pairs; past it, the least lately used (said once):
/// `crate::slfg::input_pairs_most`, 6 as before with
/// `LARP_SL_KEPT_RETIRE=0`, more with the deeper kept window of the port of
/// larpcity/larp#4409 (chrisohearn, GPL-3.0), which would otherwise run the
/// ring out and write over a pair still held.
fn ring_most() -> usize {
    crate::slfg::input_pairs_most()
}

/// Whether Streamline's copies come from the ring: wherever the next frame's
/// copy does not stand behind the queue DLSS-G holds while it reads.
fn streamline_rings(compute: bool, all: bool, own_present_queue: bool) -> bool {
    compute || all || own_present_queue
}

/// One pair would be written again by the next frame's copy while DLSS-G,
/// holding only the present's own queue, still reads it.
#[cfg(test)]
#[test]
fn a_present_queue_of_its_own_takes_the_ring_on_every_list() {
    assert!(!streamline_rings(false, false, false), "as before without the switches");
    assert!(streamline_rings(false, false, true));
    assert!(streamline_rings(true, false, false));
    assert!(streamline_rings(false, true, false));
}

fn ring_copies(depth: &ID3D12Resource, vectors: &ID3D12Resource) -> Option<Arc<InputCopies>> {
    let (depth_desc, depth_key) = describe(depth);
    let (vectors_desc, vectors_key) = describe(vectors);
    let mut ring = held(&RING);
    ring.retain(|c| c.made_for == [depth_key, vectors_key]);
    let at = match ring.iter().position(|c| Arc::strong_count(c) == 1) {
        Some(at) => at,
        None if ring.len() < ring_most() => {
            ring.push(Arc::new(make_copies(depth_desc, vectors_desc, [depth_key, vectors_key])?));
            ring.len() - 1
        }
        None => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(pairs = ring_most(), "frame generation (Streamline): every copy of the inputs is still held; the least lately used is written again (said once)");
            }
            0
        }
    };
    // The one taken goes last: the first is the least lately used.
    let copies = ring.remove(at);
    ring.push(copies.clone());
    Some(copies)
}

/// A pair of copies made for textures like `depth_desc` and `vectors_desc`.
fn make_copies(
    depth_desc: D3D12_RESOURCE_DESC,
    vectors_desc: D3D12_RESOURCE_DESC,
    made_for: [(u64, u32, i32); 2],
) -> Option<InputCopies> {
    let [depth_key, vectors_key] = made_for;
    // As the title's, less what only its own use needs: a copy is written
    // by copies and read by the feature.
    let like = |mut desc: D3D12_RESOURCE_DESC| {
        desc.Alignment = 0;
        desc.Flags &= D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL;
        desc
    };
    let made = InputCopies {
        depth: texture(&like(depth_desc), INPUT_REST)?,
        vectors: texture(&like(vectors_desc), INPUT_REST)?,
        made_for,
    };
    COPIES_MADE.fetch_add(1, Relaxed);
    tracing::debug!(
        depth = format_args!("{}x{} format {}", depth_key.0, depth_key.1, depth_key.2),
        motion_vectors = format_args!("{}x{} format {}", vectors_key.0, vectors_key.1, vectors_key.2),
        "frame generation: copies of the frame's depth and motion vectors made"
    );
    Some(made)
}

/// FAVELA: a swap chain proxy that generates itself wants the frame's inputs:
/// Streamline's or, from 14/12, Intel's (`crate::xefg`), with frame
/// generation asked for.
fn proxy_wants_inputs() -> bool {
    (crate::slfg::live() || crate::xefg::live()) && asked() != 0
}

/// FAVELA (14/12): the frames XeSS-FG is asked to generate to each of the
/// title's (`crate::xefg`): 0 off; a fixed count as asked; dynamic (ours or
/// NVIDIA's) is one, 2x (the library takes no target). `crate::xefg` keeps it
/// within what Intel's library offers.
pub(crate) fn xefg_count() -> u32 {
    xefg_count_of(asked())
}

fn xefg_count_of(asked: u32) -> u32 {
    match asked {
        0 => 0,
        DYNAMIC | DYNAMIC_NVIDIA => 1,
        n => n.min(MOST_GENERATED),
    }
}

#[cfg(test)]
#[test]
fn xefg_count_follows_the_setting() {
    assert_eq!(xefg_count_of(0), 0);
    assert_eq!(xefg_count_of(1), 1);
    assert_eq!(xefg_count_of(3), 3);
    assert_eq!(xefg_count_of(9), MOST_GENERATED);
    assert_eq!(xefg_count_of(DYNAMIC), 1);
    assert_eq!(xefg_count_of(DYNAMIC_NVIDIA), 1);
}

/// The title's upscaler dispatch was answered on `list`, the host side of
/// `title_list`: the frame's depth and motion vectors are copied where the
/// dispatch stands, and its camera is read.
pub(crate) fn dispatched(list: &HostList, title_list: This, d: &Dispatched) {
    crate::ambient::camera(d.planes, d.fov);
    // Streamline's frame generation (`crate::slfg`) tags the same copies;
    // FAVELA: Frame Warp reads the depth and the camera (`crate::framewarp`),
    // and XeSS-FG tags them too (`crate::xefg`).
    if generated_each() == 0 && !proxy_wants_inputs() && !crate::framewarp::wants_inputs() {
        return;
    }
    let _zone = larp_tracy::zone!("frame generation: copy the frame's inputs");
    let (Some((depth_copy, _)), Some((vectors_copy, _))) =
        (crate::resource::host_side_ref(d.depth), crate::resource::host_side_ref(d.vectors))
    else {
        pending_input(title_list, None);
        return;
    };
    let (depth, vectors) = (&depth_copy.texture, &vectors_copy.texture);
    // `LARP_KEEP_SRV_LAYOUT=1` (`crate::barriers::keep_srv_layout`; vodka-rdna 098203d): the two
    // textures bracketed to a copy's read from the layouts this list set them in, the copy
    // skipped where it did not set them. Without the switch: no barrier, as before.
    let (Some((mut to_copy, mut back_from_copy, depth_is_dsr)), Some((v_to, v_back, vectors_is_dsr))) = (
        crate::barriers::bracket_in_list(list, depth_copy, crate::barriers::ACCESS_COPY_SOURCE),
        crate::barriers::bracket_in_list(list, vectors_copy, crate::barriers::ACCESS_COPY_SOURCE),
    ) else {
        pending_input(title_list, None);
        return;
    };
    to_copy.extend(v_to);
    back_from_copy.extend(v_back);
    // FAVELA: a ring only for Streamline on a compute list; else as before.
    // `LARP_SL_RING_ALL=1` (`crate::slfg::ring_all`): the ring on every
    // list, so the next frame's copy never writes a pair DLSS-G may still
    // read after the present that tagged it (halo test, 12/12). And with the
    // evaluations on frame generation's own queue (`LARP_FG_COMPUTE`: the
    // next frame's copy may run on the graphics queue while the last
    // frame's evaluations still read its pair there). And with Streamline's
    // swap chain on a queue of its own (`LARP_SL_PRESENT_QUEUE`): DLSS-G then
    // holds that queue, no longer the graphics one this copy may run on.
    let own_queue = crate::presentqueue::staged().is_some();
    let copies = if (crate::slfg::live() && streamline_rings(list.kind() == crate::allocators::COMPUTE, crate::slfg::ring_all(), own_queue))
        || crate::xefg::live()
        || fg_compute_live() != FgCompute::Off
    {
        ring_copies(depth, vectors)
    } else {
        input_copies(depth, vectors)
    };
    let Some(copies) = copies else {
        pending_input(title_list, None);
        return;
    };
    const COPY_SOURCE: u32 = 0x800;
    const DEPTH_READ: u32 = 0x20;
    const NON_PIXEL_SHADER_RESOURCE: u32 = 0x40;
    // With the switch a title texture is in its read layout around the copy, which `uses` is
    // told (its diagnostics then match the layout); without it, COPY_SOURCE as before.
    let keep_srv = crate::barriers::keep_srv_layout();
    let state_of = |copy: &crate::resource::HostTexture, dsr: bool| {
        if keep_srv && copy.rest().is_none() {
            if dsr { DEPTH_READ } else { NON_PIXEL_SHADER_RESOURCE }
        } else {
            COPY_SOURCE
        }
    };
    list.uses(d.depth, depth_copy, state_of(depth_copy, depth_is_dsr));
    list.uses(d.vectors, vectors_copy, state_of(vectors_copy, vectors_is_dsr));
    // FAVELA (13/12, M0 of the DLSS SR study): these copies apart from the
    // upscaler's zone, which they otherwise fall into (`LARP_CARD_TIMES`).
    crate::cardzones::own(list, "layer: frame generation's input copies");
    // SAFETY: an open host list; the title's two textures in the layouts
    // it hands them to its upscaler in, which shaders read and so a copy
    // may (`crate::barriers`); our two, which every list leaves in their
    // state of rest.
    unsafe {
        crate::barriers::record_textures(&list.list, &to_copy);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
            transition(&copies.vectors, INPUT_REST, D3D12_RESOURCE_STATE_COPY_DEST),
        ]);
        list.list.CopyResource(&copies.depth, depth);
        list.list.CopyResource(&copies.vectors, vectors);
        list.list.ResourceBarrier(&[
            transition(&copies.depth, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
            transition(&copies.vectors, D3D12_RESOURCE_STATE_COPY_DEST, INPUT_REST),
        ]);
        crate::barriers::record_textures(&list.list, &back_from_copy);
    }
    list.hold(Box::new(copies.clone()));
    COPIED.fetch_add(1, Relaxed);
    let camera = CAMERA_SOURCE.get().and_then(|read| read());
    let mut card = None;
    if wants_card_camera() {
        let lens = DispatchLens { render: d.render, jitter: d.jitter, planes: d.planes, fov: d.fov };
        card = card_camera(&held(&CARD_CAMERAS), crate::frame::current(), &lens);
        count_card_camera(camera.as_ref(), card.as_ref());
        if fg_camera() != FgCamera::Synced {
            card = None;
        }
    }
    let inputs = Inputs {
        copies,
        render: d.render,
        vectors_size: if d.vectors_at_output { d.upscale } else { d.render },
        vectors_scale: d.vectors_scale,
        jitter: d.jitter,
        reset: d.reset,
        planes: d.planes,
        fov: d.fov,
        depth_inverted: d.depth_inverted,
        vectors_jittered: d.vectors_jittered,
        vectors_at_output: d.vectors_at_output,
        camera,
        card_camera: card,
    };
    pending_input(title_list, Some(inputs));
}

/// The title's upscaler dispatch on `title_list` failed (its evaluation, VODKA #1143): an
/// earlier dispatch's inputs on the list are replaced by the miss.
pub(crate) fn missed_upscale(title_list: This) {
    if generated_each() == 0 && !proxy_wants_inputs() && !crate::framewarp::wants_inputs() {
        return;
    }
    pending_input(title_list, None);
}

/// `inputs` (none: a miss) as the list's pending entry, carrying a cut of the entry it
/// replaces.
fn pending_input(title_list: This, mut inputs: Option<Inputs>) {
    let key = title_list as usize;
    let mut pending = held(&PENDING);
    let prior = pending.iter_mut().find(|(k, _)| *k == key).map(|(_, item)| item);
    carry_reset(prior, &mut inputs, |i| &mut i.reset);
    // (lists the title threw away without a reset or a drop seen: the oldest goes)
    if pending.len() >= 8 && !pending.iter().any(|(k, _)| *k == key) {
        pending.remove(0);
        UNSUBMITTED.fetch_add(1, Relaxed);
    }
    record_pending(&mut pending, key, inputs);
    PENDING_ANY.store(true, Relaxed);
}

fn discard_pending<T>(pending: &mut Vec<(usize, Option<T>)>, key: usize) {
    pending.retain(|(k, _)| *k != key);
}

/// A discarded recording (the list reset or dropped) never reaches [`submitted`]. Its
/// pointer can be reused for a list with no upscale at all, including a recycled list: its
/// inputs must not be taken for that one's (VODKA #1143).
pub(crate) fn discard_recording(list: This) {
    if PENDING_ANY.load(Relaxed) {
        let mut pending = held(&PENDING);
        let before = pending.len();
        discard_pending(&mut pending, list as usize);
        if pending.len() < before {
            UNSUBMITTED.fetch_add(1, Relaxed);
        }
        PENDING_ANY.store(!pending.is_empty(), Relaxed);
    }
}

/// One entry per live recording, removed at submit, list reset or drop.
fn record_pending<T>(pending: &mut Vec<(usize, Option<T>)>, key: usize, inputs: Option<T>) {
    discard_pending(pending, key);
    pending.push((key, inputs));
}

/// The entries of `lists`, in submission order, handed to `submit` and removed.
fn submit_pending<T>(pending: &mut Vec<(usize, Option<T>)>, lists: &[This], mut submit: impl FnMut(Option<T>)) {
    for &list in lists {
        if let Some(i) = pending.iter().position(|(k, _)| *k == list as usize) {
            submit(pending.remove(i).1);
        }
    }
}

/// The title submits `lists`, in this order, on the thread that presents:
/// on the card's queue now, or held by their queue and run by the next
/// present at the latest (`crate::queue::release_held`).
pub(crate) fn submitted(lists: &[This]) {
    if !PENDING_ANY.load(Relaxed) {
        return;
    }
    let mut pending = held(&PENDING);
    submit_pending(&mut pending, lists, |mut inputs| {
        let mut submitted = held(&SUBMITTED);
        // A dispatch no present took: its reset still counts (and a miss's cut).
        carry_reset(submitted.as_mut(), &mut inputs, |i| &mut i.reset);
        *submitted = Some(inputs);
    });
    PENDING_ANY.store(!pending.is_empty(), Relaxed);
}

/// FAVELA: the inputs of the dispatch last submitted, and the colour without
/// the interface of this present, for Frame Warp (`crate::framewarp`), where
/// frame generation is off: none, where the frame's camera is not one. The
/// colour's lease on its texture in the ring (larpcity/larp#4335) is kept
/// with the frame's copies, so that the ring does not write it again while
/// Frame Warp reads it.
fn offer_for_warp(hudless: Option<crate::hudless::HudlessCopy>) {
    let Some(inputs) = take_submitted() else { return };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else { return };
    let texture = hudless.as_ref().map(|h| h.texture.clone());
    crate::framewarp::offer(crate::framewarp::Frame {
        depth: inputs.copies.depth.clone(),
        keep: Box::new((inputs.copies.clone(), hudless)),
        depth_size: inputs.render,
        depth_inverted: inputs.depth_inverted,
        reset: inputs.reset,
        to_world: view.to_world,
        from_world: view.from_world,
        to_clip: view.to_clip,
        hudless: texture,
    });
}

type M4 = [[f64; 4]; 4];

fn mul(a: &M4, b: &M4) -> M4 {
    let mut out = [[0.0; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

fn single(m: &M4) -> [[f32; 4]; 4] {
    m.map(|row| row.map(|v| v as f32))
}

/// A camera as the feature wants it. Vectors are rows and a matrix stands
/// to their right, as in the title: translation in the fourth row.
#[derive(Clone, Copy)]
struct View {
    /// Camera space to the world, and back.
    to_world: M4,
    from_world: M4,
    /// Camera space to clip space without jitter, and back.
    to_clip: M4,
    from_clip: M4,
    near: f32,
    far: f32,
    /// Radians.
    fov: f32,
    aspect: f32,
    /// Of the card's own frame (`LARP_FG_CAMERA=synced`), not the title's side.
    card: bool,
}

impl View {
    /// From the title's camera, if it is one: finite, its axes of length
    /// one and at right angles, and its projection the one the dispatch
    /// names.
    fn of(camera: &Camera, inputs: &Inputs) -> Option<View> {
        View::of_dispatch(camera, inputs.planes, inputs.fov, inputs.depth_inverted)
    }

    /// [`View::of`], from what it reads of the dispatch: its two planes, its
    /// field of view in radians and whether its depth is inverted. (Split as
    /// larpcity/larp did for its Streamline camera tests, #3838.)
    fn of_dispatch(camera: &Camera, planes: [f32; 2], dispatch_fov: f32, depth_inverted: bool) -> Option<View> {
        let m = camera.matrix;
        let axis = |i: usize| [f64::from(m[i][0]), f64::from(m[i][1]), f64::from(m[i][2])];
        let (right, up, back, at) = (axis(0), axis(1), axis(2), axis(3));
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let all = [right, up, back, at];
        if !all.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        let unit = |a: [f64; 3]| (dot(a, a) - 1.0).abs() < 0.02;
        let square = |a: [f64; 3], b: [f64; 3]| dot(a, b).abs() < 0.02;
        if !(unit(right) && unit(up) && unit(back) && square(right, up) && square(up, back) && square(back, right)) {
            return None;
        }
        // Whichever way round the record has them (the title swaps the
        // dispatch's two when its depth is inverted).
        let (near, far) = (f64::from(camera.near.min(camera.far)), f64::from(camera.near.max(camera.far)));
        let fov = f64::from(camera.fov_degrees).to_radians();
        let aspect = f64::from(camera.aspect);
        if !(near > 0.0 && far > near && far.is_finite() && fov > 0.01 && fov < 3.1 && aspect > 0.1 && aspect < 10.0) {
            return None;
        }
        // The dispatch's planes and field of view come from this record.
        let (least, most) = (f64::from(planes[0].min(planes[1])), f64::from(planes[0].max(planes[1])));
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-3 * a.abs().max(b.abs());
        if !(close(near, least) && close(far, most) && close(fov, f64::from(dispatch_fov))) {
            return None;
        }
        let to_world = [
            [right[0], right[1], right[2], 0.0],
            [up[0], up[1], up[2], 0.0],
            [back[0], back[1], back[2], 0.0],
            [at[0], at[1], at[2], 1.0],
        ];
        // The inverse of a rotation and a translation.
        let from_world = [
            [right[0], up[0], back[0], 0.0],
            [right[1], up[1], back[1], 0.0],
            [right[2], up[2], back[2], 0.0],
            [-dot(at, right), -dot(at, up), -dot(at, back), 1.0],
        ];
        // The camera looks down its negative third axis; depth runs from 0
        // at the near plane to 1 at the far one, or the other way round.
        let (sx, sy) = (1.0 / ((fov / 2.0).tan() * aspect), 1.0 / (fov / 2.0).tan());
        let (a, b) = if depth_inverted {
            (near / (far - near), near * far / (far - near))
        } else {
            (far / (near - far), near * far / (near - far))
        };
        let to_clip = [[sx, 0.0, 0.0, 0.0], [0.0, sy, 0.0, 0.0], [0.0, 0.0, a, -1.0], [0.0, 0.0, b, 0.0]];
        let from_clip = [[1.0 / sx, 0.0, 0.0, 0.0], [0.0, 1.0 / sy, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, -1.0, a / b]];
        Some(View { to_world, from_world, to_clip, from_clip, near: near as f32, far: far as f32, fov: fov as f32, aspect: aspect as f32, card: false })
    }

    /// This camera's clip space to `other`'s.
    fn clip_to_clip_of(&self, other: &View) -> M4 {
        mul(&mul(&mul(&self.from_clip, &self.to_world), &other.from_world), &other.to_clip)
    }

    /// The camera in the world: its right, up and forward axes and its
    /// position.
    fn axes(&self) -> [[f32; 3]; 4] {
        let row = |i: usize, sign: f64| [0, 1, 2].map(|j| (self.to_world[i][j] * sign) as f32);
        [row(0, 1.0), row(1, 1.0), row(2, -1.0), row(3, 1.0)]
    }
}

/// A list of ours and its allocator, and our fence's value behind its
/// last run.
struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
    /// With `LARP_CARD_TIMES_OWN` (`crate::cardzones::own_times`): the
    /// timestamps of its recording ([`Own::record`]), until it is sent.
    zone: Option<crate::cardzones::Layer>,
}

/// The queues lists of ours run on: the host's graphics queue, where the
/// generation's lists always run (behind the title's frame they read), and
/// the queue the swap chain presents on, where the lists that show our
/// pictures run: the graphics queue too, unless the swap chain has a queue
/// of its own (`crate::presentqueue`). FAVELA (13/12): and frame
/// generation's own compute queue, where DLSS's evaluations run with
/// `LARP_FG_COMPUTE` ([`fg_compute`]; never the host's compute queue, whose
/// waits for the graphics queue it would take on).
const ON_GRAPHICS: usize = 0;
const ON_PRESENT: usize = 1;
const ON_COMPUTE: usize = 2;
/// How many of those there are.
const OWN_QUEUES: usize = 3;

/// The queue our lists that show pictures run on now.
fn show_queue() -> usize {
    if crate::presentqueue::in_use().is_some() { ON_PRESENT } else { ON_GRAPHICS }
}

/// Lists of ours on one queue and the fence signalled behind each.
struct OwnQueue {
    fence: ID3D12Fence,
    /// The value last signalled behind a list of ours.
    sent: u64,
    lists: Vec<OwnList>,
    /// With `LARP_CARD_TIMES_OWN`: the timestamps of lists sent on the host's
    /// graphics queue (and on [`ON_COMPUTE`]), each with the fence's value
    /// behind it, read once the fence passes it ([`Own::prune`]).
    timed: Vec<(u64, crate::cardzones::Layer)>,
    /// The queue itself where it is ours ([`ON_COMPUTE`]); none for the
    /// host's graphics queue and the swap chain's.
    queue: Option<ID3D12CommandQueue>,
    /// The type of the lists made for it.
    kind: D3D12_COMMAND_LIST_TYPE,
}

/// Whether what lists of ours named, kept until `values` on each queue
/// ([`Own::retire`]), may go now that the fences have reached `finished`.
fn passed(values: [u64; OWN_QUEUES], finished: [u64; OWN_QUEUES]) -> bool {
    values.iter().zip(finished).all(|(&value, reached)| value <= reached)
}

/// Lists of ours on each of [`ON_GRAPHICS`], [`ON_PRESENT`] and
/// [`ON_COMPUTE`], and what they name: shared by the thread that presents
/// the title's frames and the pacer, each queue's lists under a lock of
/// their own (a list is taken out of its pool while it is recorded, with no
/// lock held).
struct Own {
    queues: [Mutex<OwnQueue>; OWN_QUEUES],
    /// Things lists of ours name, each until every fence passes its value.
    retiring: Mutex<Vec<([u64; OWN_QUEUES], Box<dyn std::any::Any + Send>)>>,
}

impl Own {
    fn new(host: &Host) -> Option<Own> {
        let queue = |queue: Option<ID3D12CommandQueue>, kind| {
            // SAFETY: plain object creation.
            let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }.ok()?;
            Some(Mutex::new(OwnQueue { fence, sent: 0, lists: Vec::new(), timed: Vec::new(), queue, kind }))
        };
        // FAVELA (13/12): frame generation's own compute queue, with
        // `LARP_FG_COMPUTE` only.
        let (compute, kind) = match fg_compute_live() {
            FgCompute::Off => (None, D3D12_COMMAND_LIST_TYPE_COMPUTE),
            mode => {
                let kind = if mode == FgCompute::Direct { D3D12_COMMAND_LIST_TYPE_DIRECT } else { D3D12_COMMAND_LIST_TYPE_COMPUTE };
                let desc = D3D12_COMMAND_QUEUE_DESC {
                    Type: kind,
                    Priority: if compute_priority_high() {
                        D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0
                    } else {
                        D3D12_COMMAND_QUEUE_PRIORITY_NORMAL.0
                    },
                    ..Default::default()
                };
                // SAFETY: plain object creation.
                match unsafe { host.device.CreateCommandQueue::<ID3D12CommandQueue>(&desc) } {
                    Ok(made) => (Some(made), kind),
                    Err(e) => {
                        fall_back(format_args!("its queue could not be made ({e})"));
                        (None, kind)
                    }
                }
            }
        };
        Some(Own {
            queues: [
                queue(None, D3D12_COMMAND_LIST_TYPE_DIRECT)?,
                queue(None, D3D12_COMMAND_LIST_TYPE_DIRECT)?,
                queue(compute, kind)?,
            ],
            retiring: Mutex::new(Vec::new()),
        })
    }

    /// The values last signalled behind lists of ours, on each queue.
    fn sent(&self) -> [u64; OWN_QUEUES] {
        std::array::from_fn(|on| held(&self.queues[on]).sent)
    }

    /// What each fence has reached.
    fn finished(&self) -> [u64; OWN_QUEUES] {
        // SAFETY: our fences.
        std::array::from_fn(|on| unsafe { held(&self.queues[on]).fence.GetCompletedValue() })
    }

    /// Keeps `thing` until the lists of ours sent so far, on every queue,
    /// have finished.
    fn retire(&self, thing: Box<dyn std::any::Any + Send>) {
        let sent = self.sent();
        held(&self.retiring).push((sent, thing));
    }

    /// Lets go of what lists of ours named once every fence has passed
    /// its value. Only under the lock of [`PRESENTING`]: what is let go
    /// may be a generator's feature (AMD's context is destroyed with no lock
    /// of its own), never dropped while the title's thread generates; the
    /// pacer, showing without that lock, never calls it.
    fn prune(&self) {
        let finished = self.finished();
        // The timestamps of lists of ours that have run (`LARP_CARD_TIMES_OWN`).
        for on in [ON_GRAPHICS, ON_COMPUTE] {
            let landed: Vec<_> = {
                let mut queue = held(&self.queues[on]);
                if queue.timed.is_empty() {
                    Vec::new()
                } else {
                    let (landed, kept): (Vec<_>, Vec<_>) =
                        std::mem::take(&mut queue.timed).into_iter().partition(|(value, _)| *value <= finished[on]);
                    queue.timed = kept;
                    landed
                }
            };
            for (_, zone) in landed {
                crate::cardzones::own_landed(zone);
            }
        }
        let gone: Vec<_> = {
            let mut retiring = held(&self.retiring);
            let (gone, kept): (Vec<_>, Vec<_>) =
                std::mem::take(&mut *retiring).into_iter().partition(|(values, _)| passed(*values, finished));
            *retiring = kept;
            gone
        };
        // (Dropped with the list's lock let go.)
        drop(gone);
    }

    /// A list of ours on queue `on` whose last run has finished (a new one if
    /// none has), out of the pool until [`Own::send`] puts it back.
    fn take(&self, host: &Host, on: usize) -> Option<OwnList> {
        let finished = self.finished();
        let kind = {
            let mut queue = held(&self.queues[on]);
            if let Some(i) = queue.lists.iter().position(|l| l.sent <= finished[on]) {
                return Some(queue.lists.swap_remove(i));
            }
            queue.kind
        };
        // SAFETY: plain object creation.
        let made = unsafe {
            (|| -> windows::core::Result<OwnList> {
                let allocator: ID3D12CommandAllocator = host.device.CreateCommandAllocator(kind)?;
                let list: ID3D12GraphicsCommandList = host.device.CreateCommandList(0, kind, &allocator, None)?;
                list.Close()?;
                Ok(OwnList { allocator, list, sent: 0, zone: None })
            })()
        };
        made.map_err(|e| tracing::warn!(error = %e, "frame generation: no host list")).ok()
    }

    /// Records with `record` into `own`, a list taken from the pool; the list
    /// is closed after. With `LARP_CARD_TIMES_OWN` what it records is timed
    /// under `zone`, if one is given (`crate::cardzones::own_open`: lists
    /// that run on the host's graphics queue or on [`ON_COMPUTE`]).
    fn record(
        own: &mut OwnList,
        zone: Option<&'static str>,
        record: impl FnOnce(&ID3D12GraphicsCommandList),
    ) -> windows::core::Result<()> {
        if let Some(earlier) = own.zone.take() {
            crate::cardzones::own_unread(earlier);
        }
        // SAFETY: the list's last run has finished; `record` records into
        // an open list; the list is closed before it runs.
        unsafe {
            own.allocator.Reset()?;
            own.list.Reset(&own.allocator, None)?;
            own.zone = zone.and_then(|zone| crate::cardzones::own_open(&own.list, zone));
            record(&own.list);
            if let Some(timed) = &own.zone {
                crate::cardzones::own_close(&own.list, timed);
            }
            own.list.Close()
        }
    }

    /// Runs `own`, recorded and closed, on queue `on`, behind queue
    /// `behind.0`'s list of ours of value `behind.1` (on the card), and
    /// signals that queue's fence behind it; the list goes back to the pool.
    /// The value signalled, if it ran.
    fn send(&self, host: &Host, on: usize, mut own: OwnList, behind: Option<(usize, u64)>) -> Option<u64> {
        let behind = behind.filter(|&(other, value)| other != on && value != 0);
        // FAVELA (13/12): the graphics queue told to wait for frame
        // generation's compute queue ([`ON_COMPUTE`]), for the time between
        // lists (`crate::cardzones::WAIT_FG`).
        let waits = if on == ON_GRAPHICS && behind.is_some_and(|(other, _)| other == ON_COMPUTE) {
            crate::cardzones::WAIT_FG
        } else {
            0
        };
        // (The other queue's fence: free-threaded, never made again.)
        let behind = behind.map(|(other, value)| (held(&self.queues[other]).fence.clone(), value));
        let mut queue = held(&self.queues[on]);
        let value = queue.sent + 1;
        // Timed only on the host's graphics queue and on frame generation's
        // compute queue (`LARP_CARD_TIMES_OWN`): how it was sent, read
        // before it is.
        let mut zone = own.zone.take();
        if on == ON_PRESENT
            && let Some(unread) = zone.take()
        {
            crate::cardzones::own_unread(unread);
        }
        if on == ON_COMPUTE
            && let Some(timed) = zone.as_mut()
        {
            crate::cardzones::own_on_queue(timed, crate::queues::COMPUTE);
        }
        let row = if on == ON_COMPUTE { crate::queues::COMPUTE } else { crate::queues::GRAPHICS };
        let sending = zone.as_ref().map(|_| crate::cardzones::own_sending_on(host, row, waits));
        if waits != 0 && zone.is_none() {
            // Untimed: the title's next submission stands behind it.
            crate::cardzones::behind(crate::queues::GRAPHICS, waits);
        }
        let ran = match own.list.cast::<ID3D12CommandList>() {
            Ok(list) => match on {
                ON_PRESENT => match crate::presentqueue::in_use() {
                    Some(present) => present.run(&list, behind.as_ref().map(|(f, v)| (f, *v)), &queue.fence, value),
                    None => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
                },
                ON_COMPUTE => match queue.queue.as_ref() {
                    // SAFETY: a closed list of this queue's type, our queue
                    // and our fences.
                    Some(ours) => unsafe {
                        (|| -> windows::core::Result<()> {
                            if let Some((other, at)) = &behind {
                                ours.Wait(other, *at)?;
                            }
                            ours.ExecuteCommandLists(&[Some(list.clone())]);
                            ours.Signal(&queue.fence, value)
                        })()
                    },
                    None => Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
                },
                _ => host.run_own(&list, behind.as_ref().map(|(f, v)| (f, *v)), &queue.fence, value, zone.is_some()),
            },
            Err(e) => Err(e),
        };
        match (zone, sending, ran.is_ok()) {
            (Some(mut timed), Some(sending), true) => {
                crate::cardzones::own_sent(&mut timed, sending);
                queue.timed.push((value, timed));
            }
            (Some(unread), _, _) => crate::cardzones::own_unread(unread),
            _ => {}
        }
        let sent = match ran {
            Ok(()) => {
                queue.sent = value;
                own.sent = value;
                Some(value)
            }
            Err(e) => {
                tracing::warn!(error = %e, "frame generation: a list of ours did not run");
                None
            }
        };
        queue.lists.push(own);
        sent
    }

    /// Waits until every list of ours has run (bounded: a removed device
    /// never signals).
    fn wait(&self) {
        let until = Instant::now() + Duration::from_secs(2);
        let sent = self.sent();
        loop {
            let finished = self.finished();
            if passed(sent, finished) || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    }
}

/// FAVELA (13/12): where DLSS frame generation's evaluations run
/// (`LARP_FG_COMPUTE`, [`fg_compute`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum FgCompute {
    /// On the host's graphics queue, in the list that copies the title's
    /// picture, as before (`0`, unset).
    Off,
    /// On a compute queue of frame generation's own (`1`).
    Compute,
    /// On a second direct queue of its own (`direct`): the same order, for
    /// a driver or an NGX that will not evaluate on a compute list.
    Direct,
}

/// [`FgCompute`] of the value of `LARP_FG_COMPUTE`, and a warning where the
/// value is none of its words.
fn fg_compute_from(value: Option<&str>) -> (FgCompute, Option<String>) {
    match value.map(str::trim) {
        None | Some("" | "0") => (FgCompute::Off, None),
        Some("1") => (FgCompute::Compute, None),
        Some(v) if v.eq_ignore_ascii_case("direct") => (FgCompute::Direct, None),
        Some(v) => (
            FgCompute::Off,
            Some(format!(
                "LARP_FG_COMPUTE={v:?} is not 0, 1 or direct: read as 0 (frame generation's evaluations stay on the graphics queue)"
            )),
        ),
    }
}

/// The title's graphics submissions after its present behind which the
/// first generated picture is shown ([`after_title_graphics_submit`]), from
/// `LARP_FG_COMPUTE_AFTER`: 1 unless a number from 1 to 16 is given.
fn compute_after_from(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).filter(|k| (1..=16).contains(k)).unwrap_or(1)
}

/// FAVELA (13/12): DLSS frame generation's evaluations on a queue of its own
/// (`LARP_FG_COMPUTE`; off unless `1` or `direct`). Off, as before: one list
/// of ours on the graphics queue copies the title's picture and evaluates,
/// after the title's frame and before its next one, and the first generated
/// picture is shown behind it at the title's present; the graphics queue
/// runs the evaluations (2.4 ms a frame at 4K on the 5090 Laptop, the
/// queue about all busy) and nothing of the title's alongside. On:
///
/// - the graphics queue runs only the picture's copy and readies our
///   pictures (a short list, [`crate::cardzones::OWN_PRELUDE`]) and
///   signals our fence;
/// - a compute list of ours (`direct`: a direct list) evaluates on frame
///   generation's own queue behind that fence ([`ON_COMPUTE`]; NGX's
///   frame generation takes any queue but a copy queue, `nvsdk_ngx.h`, and
///   Streamline itself runs it on a compute queue, `sl.dlss_g.json`
///   `useCompute`), with the feature made on it at the first frame;
/// - the first generated picture is shown on the graphics queue behind the
///   title's next `LARP_FG_COMPUTE_AFTER` graphics submissions (1 unless
///   set), behind a wait for those evaluations; the list that shows it
///   first puts our pictures back where shows read them, since a compute
///   list may not name the pixel shaders' read. Whatever comes first shows
///   it: that submission ([`after_title_graphics_submit`]), the pacer at
///   the time of the next picture, or the title's next present.
///
/// FSR's frame generation stays as it was. Where NGX refuses a compute list,
/// or our queue will not take it, it goes off for the rest of the run and
/// the evaluations go back to the graphics queue ([`fall_back`]); frame
/// generation itself is not given up for it. `LARP_FG_PACER_UNLOCKED` and
/// `LARP_FG_PRESENT_QUEUE` are not taken with it (said once).
fn fg_compute() -> FgCompute {
    static MODE: OnceLock<FgCompute> = OnceLock::new();
    *MODE.get_or_init(|| {
        let (mode, warning) = fg_compute_from(std::env::var("LARP_FG_COMPUTE").ok().as_deref());
        if let Some(warning) = warning {
            tracing::warn!(target: "larp_gpu::host", "{warning}");
        }
        if mode != FgCompute::Off {
            let (value, list) =
                if mode == FgCompute::Direct { ("direct", "a DIRECT list of a second direct queue") } else { ("1", "a COMPUTE list") };
            tracing::info!(
                target: "larp_gpu::host",
                "frame generation on its own compute queue (LARP_FG_COMPUTE={value}): NGX evaluates on {list} behind the \
                 title's picture (graphics fence); the first generated picture is shown after the title's graphics \
                 submission {}{}",
                compute_after(),
                if compute_priority_high() { "; the queue at high priority (LARP_FG_COMPUTE_PRIORITY=high)" } else { "" },
            );
            for ignored in ["LARP_FG_PACER_UNLOCKED", "LARP_FG_PRESENT_QUEUE"] {
                if std::env::var(ignored).is_ok_and(|v| v.trim() == "1") {
                    tracing::warn!(
                        target: "larp_gpu::host",
                        "{ignored}=1 is not taken with LARP_FG_COMPUTE (frame generation's own queue)"
                    );
                }
            }
        }
        mode
    })
}

/// Set once [`fall_back`] turned [`fg_compute`] off for the rest of the run.
static FG_COMPUTE_FELL: AtomicBool = AtomicBool::new(false);

/// [`fg_compute`], unless it fell back ([`fall_back`]).
fn fg_compute_live() -> FgCompute {
    if FG_COMPUTE_FELL.load(Relaxed) { FgCompute::Off } else { fg_compute() }
}

/// Whether `LARP_FG_COMPUTE` asks for frame generation's own queue
/// ([`fg_compute`]): the swap chain then presents on the graphics queue
/// (`crate::presentqueue::wanted`).
pub(crate) fn fg_compute_asked() -> bool {
    fg_compute() != FgCompute::Off
}

/// [`compute_after_from`] of `LARP_FG_COMPUTE_AFTER`, read once.
fn compute_after() -> u32 {
    static AFTER: OnceLock<u32> = OnceLock::new();
    *AFTER.get_or_init(|| compute_after_from(std::env::var("LARP_FG_COMPUTE_AFTER").ok().as_deref()))
}

/// Whether frame generation's own queue is made at high priority
/// (`LARP_FG_COMPUTE_PRIORITY=high`; normal unless set).
fn compute_priority_high() -> bool {
    static HIGH: OnceLock<bool> = OnceLock::new();
    *HIGH.get_or_init(|| std::env::var("LARP_FG_COMPUTE_PRIORITY").is_ok_and(|v| v.trim().eq_ignore_ascii_case("high")))
}

/// [`fg_compute`] goes off for the rest of the run, for `why`: frame
/// generation goes on with the evaluations on the graphics queue, as with
/// it off (it is not given up, [`give_up`]).
fn fall_back(why: std::fmt::Arguments) {
    if !FG_COMPUTE_FELL.swap(true, Relaxed) {
        tracing::error!(
            target: "larp_gpu::host",
            "frame generation on its own compute queue (LARP_FG_COMPUTE) is off for the rest of the run: {why}; its \
             evaluations go back to the graphics queue"
        );
    }
}

/// How a frame's generation goes, by [`fg_compute`] and the generator.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Plan {
    /// One list of ours on the graphics queue copies the picture and
    /// generates, as before.
    OneGraphicsList,
    /// The picture's copy on the graphics queue, DLSS's evaluations on
    /// frame generation's own queue ([`ON_COMPUTE`]).
    PreludeAndCompute,
}

fn plan_for(mode: FgCompute, generator: Generator) -> Plan {
    match (mode, generator) {
        (FgCompute::Off, _) | (_, Generator::Fsr) => Plan::OneGraphicsList,
        (FgCompute::Compute | FgCompute::Direct, Generator::Dlss) => Plan::PreludeAndCompute,
    }
}

/// The title's graphics submissions since its last present, while a first
/// generated picture waits to be shown behind them
/// ([`after_title_graphics_submit`]).
struct SincePresent(AtomicU32);

impl SincePresent {
    /// At the title's present: none yet.
    fn reset(&self) {
        self.0.store(0, Relaxed);
    }

    /// The title submitted to one of its queues (`graphics`: its graphics
    /// queue): whether that was its `k`-th graphics submission since its
    /// present or a later one. Other queues' submissions do not count.
    fn submitted(&self, graphics: bool, k: u32) -> bool {
        if !graphics {
            return false;
        }
        self.0.fetch_add(1, Relaxed) + 1 >= k
    }
}

static SINCE_PRESENT: SincePresent = SincePresent(AtomicU32::new(0));

/// Whether a first generated picture waits to be shown
/// ([`Presenting::first`]), read without the presenting side's lock.
static FIRST_PENDING: AtomicBool = AtomicBool::new(false);

// FAVELA (13/12, `LARP_FG_COMPUTE`), since the last report: evaluations
// recorded on frame generation's own queue, of those NGX refused, frames
// generated on the graphics queue after [`fall_back`], and by whom the
// first generated picture was shown ([`FIRST_BY_SUBMISSION`] and on).
static COMPUTE_EVALUATIONS: AtomicU64 = AtomicU64::new(0);
static COMPUTE_REFUSED: AtomicU64 = AtomicU64::new(0);
static COMPUTE_FELL_BACK: AtomicU64 = AtomicU64::new(0);
static FIRST_BY: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
const FIRST_BY_SUBMISSION: usize = 0;
const FIRST_BY_PACER: usize = 1;
const FIRST_BY_PRESENT: usize = 2;

/// The title submitted to its graphics queue (`crate::queue`, on the thread
/// that presents, after the submission went to its queue): behind its
/// `LARP_FG_COMPUTE_AFTER`-th graphics submission since its present, the
/// first generated picture of its last frame, made on frame generation's own
/// queue, is shown ([`fg_compute`]). The picture's list waits on the card for
/// the evaluations: those run while the title's submissions ahead of it do.
/// Where the pacer holds the presenting side, the next submission (or the
/// pacer, or the next present) shows it.
pub(crate) fn after_title_graphics_submit() {
    if !FIRST_PENDING.load(Relaxed) || !SINCE_PRESENT.submitted(true, compute_after()) {
        return;
    }
    let Some(host) = crate::host::host() else { return };
    let mut presenting = match PRESENTING.try_lock() {
        Ok(presenting) => presenting,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return,
    };
    if let Some(p) = presenting.as_mut() {
        p.show_first(host, Shower::Title, FIRST_BY_SUBMISSION);
    }
    drop(presenting);
    pacertimer::wake();
    WAITING.notify_one();
}

/// With [`fg_compute`], behind the card map's report: frame generation's own
/// queue per frame of the title's, over `frames` (the proof line).
pub(crate) fn compute_line(frames: f64) {
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames.max(1.0);
    let (evaluations, refused, fell) = (take(&COMPUTE_EVALUATIONS), take(&COMPUTE_REFUSED), take(&COMPUTE_FELL_BACK));
    let by = FIRST_BY.each_ref().map(take);
    if fg_compute() == FgCompute::Off {
        return;
    }
    let [made, stood] = crate::cardzones::fg_compute_ms();
    let ms = |v: Option<f64>, needs: &str| v.map_or_else(|| format!("not measured ({needs})"), |v| format!("{v:.3} ms"));
    tracing::info!(
        target: "larp_gpu::host",
        "frame generation on the compute queue per frame: evaluations {evaluations:.2} (refused {refused:.2}, fell back \
         {fell:.2}); first picture shown by the title's submission {:.2}, by the pacer {:.2}, at the next present {:.2}; \
         compute queue {}; graphics stood at our wait {}{}",
        by[FIRST_BY_SUBMISSION],
        by[FIRST_BY_PACER],
        by[FIRST_BY_PRESENT],
        ms(made, "LARP_CARD_TIMES=1 and LARP_CARD_TIMES_OWN=1"),
        ms(stood, "LARP_CARD_TIMES=1"),
        if FG_COMPUTE_FELL.load(Relaxed) { "; off for the rest of the run (fell back)" } else { "" },
    );
}

/// Records the barriers that put our pictures, written or read by the
/// evaluations on frame generation's own queue, back in their states of
/// rest (`hudless`: the colour without the interface they read): on the
/// graphics queue, since a compute list may not name a pixel shader's read.
///
/// # Safety
/// An open list of ours on the graphics queue; our pictures in the states
/// the prelude left them in ([`record_prelude_states`]).
unsafe fn record_postlude(list: &ID3D12GraphicsCommandList, pictures: &Pictures, hudless: Option<&ID3D12Resource>) {
    let mut back: Vec<_> =
        pictures.generated.iter().map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST)).collect();
    back.push(transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, PICTURE_REST));
    if let Some(hudless) = hudless {
        back.push(transition(hudless, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST));
    }
    // SAFETY: as the caller says.
    unsafe { list.ResourceBarrier(&back) };
}

/// Records the barriers that ready our pictures for the evaluations on
/// frame generation's own queue: the generated ones to be written, the
/// colour without the interface (`hudless`) to be read; the kept one is
/// readied by [`record_picture_copy`].
///
/// # Safety
/// An open list of ours on the graphics queue; our pictures at rest.
unsafe fn record_prelude_states(list: &ID3D12GraphicsCommandList, pictures: &Pictures, hudless: Option<&ID3D12Resource>) {
    let mut to: Vec<_> =
        pictures.generated.iter().map(|g| transition(g, PICTURE_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)).collect();
    if let Some(hudless) = hudless {
        to.push(transition(hudless, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
    }
    // SAFETY: as the caller says.
    unsafe { list.ResourceBarrier(&to) };
}

/// Sends the postlude alone ([`record_postlude`]) on the graphics queue,
/// behind the evaluations of value `eval` on frame generation's own queue
/// (none: they never ran): where the list that shows the first generated
/// picture did not run, or will not. Whether it ran.
fn send_postlude(own: &Own, host: &Host, pictures: &Pictures, hudless: Option<&ID3D12Resource>, eval: Option<u64>) -> bool {
    let Some(mut list) = own.take(host, ON_GRAPHICS) else { return false };
    // SAFETY: an open list of ours on the graphics queue, our pictures as
    // the prelude left them.
    let recorded = Own::record(&mut list, None, |list| unsafe { record_postlude(list, pictures, hudless) });
    let ran = match recorded {
        Ok(()) => own.send(host, ON_GRAPHICS, list, eval.map(|v| (ON_COMPUTE, v))).is_some(),
        Err(e) => {
            tracing::warn!(error = %e, "frame generation: a list of ours did not run");
            held(&own.queues[ON_GRAPHICS]).lists.push(list);
            false
        }
    };
    if !ran {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::error!(
                target: "larp_gpu::host",
                "frame generation (LARP_FG_COMPUTE): our pictures could not be put back in their states of rest (said once)"
            );
        }
    }
    ran
}

/// What still waits to be shown of the title's last frame, at its next
/// present ([`Presenting::catch_up`]): the pictures shown now, in this order
/// (the first generated one where it waits, `first_pending`, never let go;
/// then the title's own), and how many generated ones are let go.
fn catch_up_order(first_pending: bool, waiting: impl IntoIterator<Item = (Instant, Shown)>) -> (Vec<Shown>, u64) {
    let mut shows: Vec<Shown> = first_pending.then_some(Shown::Generated(0)).into_iter().collect();
    let mut dropped = 0;
    for (_, shown) in waiting {
        match shown {
            Shown::Generated(_) => dropped += 1,
            Shown::Kept => shows.push(Shown::Kept),
        }
    }
    (shows, dropped)
}

/// Whether the pacer shows the first generated picture now, at `now`
/// (`first_pending`: one waits; `front`: when the next picture that waits is
/// due): before that picture, once it is due.
fn pacer_shows_first_now(first_pending: bool, front: Option<Instant>, now: Instant) -> bool {
    first_pending && front.is_some_and(|at| at <= now)
}

#[cfg(test)]
mod compute_tests {
    use super::*;

    #[test]
    fn the_switch_reads_0_1_direct_and_anything_else_as_0() {
        assert_eq!(fg_compute_from(None), (FgCompute::Off, None));
        assert_eq!(fg_compute_from(Some("0")), (FgCompute::Off, None));
        assert_eq!(fg_compute_from(Some(" ")), (FgCompute::Off, None));
        assert_eq!(fg_compute_from(Some("1")), (FgCompute::Compute, None));
        assert_eq!(fg_compute_from(Some(" 1 ")), (FgCompute::Compute, None));
        assert_eq!(fg_compute_from(Some("direct")), (FgCompute::Direct, None));
        assert_eq!(fg_compute_from(Some("DIRECT")), (FgCompute::Direct, None));
        for junk in ["2", "on", "yes", "compute", "-1"] {
            let (mode, warning) = fg_compute_from(Some(junk));
            assert_eq!(mode, FgCompute::Off, "{junk}");
            assert!(warning.is_some_and(|w| w.contains("read as 0")), "{junk}");
        }
    }

    #[test]
    fn the_submission_count_is_one_unless_one_to_sixteen() {
        assert_eq!(compute_after_from(None), 1);
        assert_eq!(compute_after_from(Some("2")), 2);
        assert_eq!(compute_after_from(Some(" 16 ")), 16);
        for junk in ["0", "17", "x", "", "-2"] {
            assert_eq!(compute_after_from(Some(junk)), 1, "{junk}");
        }
    }

    /// With the switch at 0 the plan is the one of before: one list on the
    /// graphics queue; FSR keeps it with the switch on.
    #[test]
    fn off_keeps_one_graphics_list_and_fsr_is_never_moved() {
        assert_eq!(plan_for(FgCompute::Off, Generator::Dlss), Plan::OneGraphicsList);
        assert_eq!(plan_for(FgCompute::Off, Generator::Fsr), Plan::OneGraphicsList);
        assert_eq!(plan_for(FgCompute::Compute, Generator::Fsr), Plan::OneGraphicsList);
        assert_eq!(plan_for(FgCompute::Direct, Generator::Fsr), Plan::OneGraphicsList);
        assert_eq!(plan_for(FgCompute::Compute, Generator::Dlss), Plan::PreludeAndCompute);
        assert_eq!(plan_for(FgCompute::Direct, Generator::Dlss), Plan::PreludeAndCompute);
    }

    #[test]
    fn only_graphics_submissions_count_and_a_present_starts_anew() {
        let since = SincePresent(AtomicU32::new(0));
        // k = 2: compute submissions never count.
        assert!(!since.submitted(false, 2));
        assert!(!since.submitted(false, 2));
        assert!(!since.submitted(true, 2));
        assert!(since.submitted(true, 2));
        // Past k it stays due (the picture is shown at the first chance).
        assert!(since.submitted(true, 2));
        since.reset();
        assert!(!since.submitted(true, 2));
        assert!(!since.submitted(false, 2));
        assert!(since.submitted(true, 2));
        // k = 1: the first graphics submission.
        since.reset();
        assert!(!since.submitted(false, 1));
        assert!(since.submitted(true, 1));
    }

    #[test]
    fn prune_lets_go_only_past_all_three_fences() {
        assert!(passed([0, 0, 0], [0, 0, 0]));
        assert!(passed([3, 0, 5], [3, 0, 5]));
        assert!(passed([3, 0, 5], [4, 1, 9]));
        // The compute queue's evaluations not yet run.
        assert!(!passed([3, 0, 5], [3, 0, 4]));
        // The graphics queue's show not yet run.
        assert!(!passed([3, 0, 5], [2, 0, 5]));
        assert!(!passed([3, 1, 5], [3, 0, 5]));
    }

    #[test]
    fn the_first_generated_picture_goes_before_what_waits() {
        let t = Instant::now();
        let waiting = [(t, Shown::Generated(1)), (t, Shown::Kept)];
        // At the title's next present: the first generated picture is shown,
        // not let go, then the title's own; the others are let go.
        assert!(catch_up_order(true, waiting) == (vec![Shown::Generated(0), Shown::Kept], 1));
        assert!(catch_up_order(false, waiting) == (vec![Shown::Kept], 1));
        assert!(catch_up_order(true, []) == (vec![Shown::Generated(0)], 0));
        // The pacer shows it before any picture that is due.
        assert!(pacer_shows_first_now(true, Some(t), t));
        assert!(!pacer_shows_first_now(true, Some(t + Duration::from_millis(5)), t));
        assert!(!pacer_shows_first_now(false, Some(t), t));
        assert!(!pacer_shows_first_now(true, None, t));
    }
}

/// FAVELA (10/12): whether the pacer lets go of the presenting side's lock
/// while it shows a picture (`LARP_FG_PACER_UNLOCKED=1`; off unless set):
/// it takes the picture that is due, and what showing it needs, under the
/// lock, and records, sends and presents it without. The title's present
/// then never waits for the pacer's recording, and the first generated
/// picture of a frame is shown by the pacer too, the moment the title's
/// present has put it there (it no longer presents on the title's thread).
/// It waits for the pacer's `Present` only where the swap chain presents on
/// the graphics queue (no `LARP_FG_PRESENT_QUEUE`): a generation sent there
/// between a show's list and its `Present` would hold that flip back by the
/// generation's time on the card, so the title's generation still waits for
/// the `Present` ([`SHOWING`]); with the swap chain's own queue it waits only
/// for the show's list to be sent ([`SENDING`]).
/// The same pictures at the same times; the title's own picture of a frame
/// still to be shown when the next frame comes is shown on the title's
/// thread as before, ahead of the next generation.
fn pacer_unlocked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        // FAVELA (13/12): not with frame generation's own queue
        // (`LARP_FG_COMPUTE`, which says so).
        let on = std::env::var("LARP_FG_PACER_UNLOCKED").is_ok_and(|v| v.trim() == "1") && !fg_compute_asked();
        if on {
            tracing::info!("frame generation: the pacer shows without the presenting side's lock (LARP_FG_PACER_UNLOCKED=1)");
        }
        on
    })
}

/// Held through the showing of one of our pictures (its list recorded and
/// sent, then the swap chain's `Present`), and by the title's thread around
/// the sending of a generation's list where shows run on the graphics queue
/// ([`pacer_unlocked`]): no two pictures are shown at once, they reach the
/// swap chain in the order they are shown, and a generation is sent neither
/// before the list of a show taken ahead of it nor between that list and
/// its `Present`. Taken after [`PRESENTING`] where both are.
static SHOWING: Mutex<()> = Mutex::new(());

/// Held while a show's list is recorded and sent (inside [`SHOWING`], let
/// go before the `Present`), and by the title's thread around the sending of
/// a generation's list where shows run on the swap chain's own queue: a
/// generation never overwrites pictures a show taken ahead of it reads
/// before that show's list is sent (the generation then waits for it on the
/// card). Taken after [`SHOWING`].
static SENDING: Mutex<()> = Mutex::new(());

/// One of our pictures to show, with what showing it needs: taken under
/// the lock of [`PRESENTING`], shown with or without it ([`show_job`]).
struct ShowJob {
    own: Arc<Own>,
    swap_chain: IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    pictures: Arc<Pictures>,
    shown: Shown,
    /// The graphics queue's list of ours that made the pictures: its value.
    made_at: u64,
    /// FAVELA (13/12, `LARP_FG_COMPUTE`): the first generated picture of a
    /// frame made on frame generation's own queue: the value of that
    /// queue's fence behind the evaluations, which the list waits for on
    /// the card, and the colour without the interface they read. The list
    /// first puts our pictures back in their states of rest
    /// ([`record_postlude`]).
    first: Option<(u64, Option<ID3D12Resource>)>,
    /// Under AMD's swap chain (`LARP_FSR_FG_PROXY`): the interface its present callback draws
    /// over every picture it shows, real and generated, and so not drawn here (larp-amd
    /// 72e34e07, a4d98c24).
    proxy_ui: Option<crate::fsrfg::PresentUi>,
}

/// Shows one of our pictures ([`show_held`]) under [`SHOWING`] and
/// [`SENDING`], taken here (the wait for them timed).
fn show_job(host: &Host, job: &ShowJob, by: Shower) -> Option<(usize, u64)> {
    let asked = Instant::now();
    let _showing = held(&SHOWING);
    let sending = held(&SENDING);
    spans::step(by, Step::Wait, asked.elapsed());
    show_held(host, job, by, sending)
}

/// Shows one of our pictures: put into the swap chain's buffer on a list of
/// ours, with the planes over it, then presented. The caller holds
/// [`SHOWING`], and gives [`SENDING`], let go here once the list is sent.
/// The queue the list ran on and its value, if it ran.
fn show_held(host: &Host, job: &ShowJob, by: Shower, sending: MutexGuard<'static, ()>) -> Option<(usize, u64)> {
    spans::shown(by);
    let recording = Instant::now();
    let pictures = &job.pictures;
    let source = match job.shown {
        Shown::Kept => &pictures.kept,
        Shown::Generated(i) => &pictures.generated[i],
    };
    // SAFETY: our swap chain.
    let back = unsafe {
        let index = job.swap_chain.GetCurrentBackBufferIndex();
        job.swap_chain.GetBuffer::<ID3D12Resource>(index)
    };
    let Ok(back) = back else { return None };
    let (size, format) = job.window;
    // Under AMD's swap chain the interface is its present callback's ([`ShowJob::proxy_ui`]),
    // and the picture goes into the viewport that frame was prepared for.
    let amd_ui = job.proxy_ui.is_some();
    let viewport = job.proxy_ui.as_ref().map_or_else(|| crate::planes::aspect_viewport(size), |ui| ui.viewport);
    // Copied where it has the window's size, drawn stretched where not.
    let whole = [pictures.made_for.0, pictures.made_for.1] == size
        && !crate::planes::exposure_active()
        && viewport.is_none();
    // The layer's panel over the picture, if one shows: its buffer.
    let mut panel = None;
    let on = show_queue();
    let mut list = job.own.take(host, on)?;
    let recorded = Own::record(&mut list, (on == ON_GRAPHICS).then_some(crate::cardzones::OWN_SHOWS), |list| {
        if let Some((_, hudless)) = &job.first {
            // SAFETY: an open list of ours on the graphics queue (no queue
            // of the swap chain's with `LARP_FG_COMPUTE`), our pictures as
            // the prelude left them; it runs behind the evaluations.
            unsafe { record_postlude(list, pictures, hudless.as_ref()) };
        }
        let mut state = D3D12_RESOURCE_STATE_PRESENT;
        let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
            if *state != next {
                // SAFETY: an open list of ours and the swap chain's
                // current buffer, in the state the list left it in.
                unsafe { list.ResourceBarrier(&[transition(&back, *state, next)]) };
                *state = next;
            }
        };
        // SAFETY: an open list of ours, the swap chain's current buffer
        // and textures of ours in their states of rest.
        unsafe {
            if whole {
                to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyResource(&back, source);
            }
            if !whole || (!amd_ui && !pictures.over.is_empty()) {
                to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                let target = host.rtv(0, Some(&back), None);
                if !whole {
                    let viewed = DXGI_FORMAT(pictures.made_for.2);
                    crate::planes::record_to(host, list, target, size, format, source, viewed, false, viewport);
                }
                if !amd_ui {
                    for (plane, viewed) in &pictures.over {
                        crate::planes::record_to(host, list, target, size, format, plane, *viewed, true, viewport);
                    }
                }
            }
            if !amd_ui && crate::overlay::shown() {
                to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                panel = crate::overlay::record(host, list, &back, format, size[0], size[1]);
            }
            to(&mut state, D3D12_RESOURCE_STATE_PRESENT);
        }
    });
    spans::step(by, Step::Record, recording.elapsed());
    let send_started = Instant::now();
    let sent = match recorded {
        // On the swap chain's own queue: behind the generation that made the
        // pictures, on the card.
        // FAVELA (`LARP_FG_COMPUTE`): the first generated picture, behind
        // the evaluations on frame generation's own queue.
        Ok(()) => {
            let behind = match &job.first {
                Some((eval, _)) => (ON_COMPUTE, *eval),
                None => (ON_GRAPHICS, job.made_at),
            };
            job.own.send(host, on, list, Some(behind))
        }
        Err(e) => {
            tracing::warn!(error = %e, "frame generation: a list of ours did not run");
            held(&job.own.queues[on]).lists.push(list);
            None
        }
    };
    spans::step(by, Step::Send, send_started.elapsed());
    if let Some(panel) = panel {
        // Until that list has run (or at once, if it did not).
        job.own.retire(Box::new(panel));
    }
    let value = sent?;
    // The pictures it reads, until it has run: the presenting side may put
    // others in their place (and let these go) before the pacer, showing
    // without its lock, is done with them.
    job.own.retire(Box::new(job.pictures.clone()));
    // Sent: a generation may now be sent behind it.
    drop(sending);
    // Under AMD's swap chain: the interface its present callback draws from this Present on.
    if amd_ui {
        crate::fsrfg::set_interface(job.proxy_ui.clone());
    }
    // (AMD's Anti-Lag 2 is told which of the pictures this is, just
    // before its Present)
    crate::antilag::frame_type(matches!(job.shown, Shown::Generated(_)));
    let presenting = Instant::now();
    {
        let _zone = larp_tracy::zone!("frame generation: swap chain Present");
        // SAFETY: our swap chain, whose current buffer a list on the queue writes.
        crate::host::presented(unsafe { job.swap_chain.Present(0, crate::host::present_flags()) });
    }
    // A present on the host's graphics queue takes no timestamps (`LARP_CARD_TIMES_OWN`).
    if on == ON_GRAPHICS {
        crate::cardzones::untimed_sent(crate::queues::GRAPHICS);
    }
    if on == ON_PRESENT
        && let Some(present) = crate::presentqueue::in_use()
    {
        present.presented();
    }
    spans::step(by, Step::Present, presenting.elapsed());
    PRESENTED.fetch_add(1, Relaxed);
    Some((on, value))
}

/// The pictures of ours a frame goes through: the title's own, kept until
/// it is shown, and the generated ones; and our copies of the planes the
/// title lays over its picture, each with the format it is read in.
struct Pictures {
    kept: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    /// Under AMD's swap chain (`LARP_FSR_FG_PROXY`): our copy of the colour without the
    /// interface, which its generation reads at Present, after our list ran and after the
    /// title's ring texture may be written again (larp-amd a4d98c24).
    proxy_hudless: Option<ID3D12Resource>,
    over: Vec<(ID3D12Resource, DXGI_FORMAT)>,
    made_for: (u32, u32, i32),
    /// Width, height and format of each of the title's planes over it.
    over_for: Vec<(u64, u32, i32)>,
}

/// What a generator's feature is made for: one is made again when any of
/// it changes.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Made {
    generator: Generator,
    /// The pictures' width, height and format (under AMD's swap chain, the back buffer's:
    /// the colour its generation reads, larp-amd a4d98c24).
    picture: (u32, u32, i32),
    render: [u32; 2],
    /// FSR's creation flags ([`crate::fsrfg::flags`]); 0 for DLSS.
    flags: u32,
}

/// A generator's feature: NGX's, or AMD's context.
struct Feature {
    of: Of,
    made_for: Made,
}

enum Of {
    Ngx(NgxFeature),
    Fsr(crate::fsrfg::Context),
}

/// NGX's feature and the map it is evaluated with.
struct NgxFeature {
    handle: usize,
    params: usize,
}

impl Drop for NgxFeature {
    fn drop(&mut self) {
        let Some(ngx) = crate::dlss::ngx() else { return };
        let _held = crate::dlss::lock();
        // SAFETY: a handle and a map from the core; every list of ours that
        // evaluated the feature has run ([`Presenting::retire`], or waited
        // for when frame generation goes off: [`switch`]).
        unsafe {
            let result = (ngx.release)(self.handle as *mut c_void);
            if !succeeded(result) {
                tracing::warn!(result = format_args!("{result:#x}"), "DLSS frame generation: the feature could not be released");
            }
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

/// One of our pictures to show.
#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Generated(usize),
    Kept,
}

/// A late pacer cannot display pictures at deadlines already passed.
/// Keep the newest one due, but never skip the title's own picture, nor the
/// first generated one (shown by the pacer with [`pacer_unlocked`]): the
/// steps of the pictures after it start when the card has made it (the
/// anchor), and there is none if it is skipped.
fn take_due(waiting: &mut VecDeque<(Instant, Shown)>, now: Instant) -> Option<(Shown, u64)> {
    let mut skipped = 0;
    while let Some(&(at, shown)) = waiting.front() {
        if at > now { break; }
        waiting.pop_front();
        if matches!(shown, Shown::Kept | Shown::Generated(0)) || waiting.front().is_none_or(|&(next, _)| next > now) {
            return Some((shown, skipped));
        }
        skipped += 1;
    }
    None
}

#[cfg(test)]
#[test]
fn late_pacer_skips_only_superseded_generated_pictures() {
    let t = Instant::now();
    let at = |ms| t + Duration::from_millis(ms);
    let batch = || VecDeque::from([(at(8), Shown::Generated(1)), (at(16), Shown::Generated(2)), (at(24), Shown::Kept)]);
    let mut q = batch();
    assert!(take_due(&mut q, at(7)).is_none());
    for (ms, want) in [(8, Shown::Generated(1)), (16, Shown::Generated(2)), (24, Shown::Kept)] {
        assert!(take_due(&mut q, at(ms)) == Some((want, 0)));
    }
    let mut q = batch();
    assert!(take_due(&mut q, at(17)) == Some((Shown::Generated(2), 1)));
    assert!(take_due(&mut q, at(24)) == Some((Shown::Kept, 0)));
    let mut q = batch();
    assert!(take_due(&mut q, at(40)) == Some((Shown::Kept, 2)));
    assert!(q.is_empty());
    // The first generated picture, late, is shown all the same; the ones
    // after it are skipped as before.
    let mut q = batch();
    q.push_front((at(0), Shown::Generated(0)));
    assert!(take_due(&mut q, at(17)) == Some((Shown::Generated(0), 0)));
    assert!(take_due(&mut q, at(17)) == Some((Shown::Generated(2), 1)));
    assert!(take_due(&mut q, at(24)) == Some((Shown::Kept, 0)));
}

/// Everything the presenting side has, under one lock: the thread that
/// presents the title's frames and [`pacer`] take turns.
struct Presenting {
    swap_chain: IDXGISwapChain3,
    /// The size and format of the swap chain's buffers.
    window: ([u32; 2], DXGI_FORMAT),
    /// Lists of ours, our fences, and what the lists name.
    own: Arc<Own>,
    /// This presenting side among those made (a pacer that showed without the
    /// lock finds it again by it).
    id: u64,
    /// The graphics queue's value behind the list that made the pictures.
    made_at: u64,
    pictures: Option<Arc<Pictures>>,
    feature: Option<Arc<Feature>>,
    /// What a feature that could not be made was asked for: not asked again.
    refused: Option<Made>,
    /// The waits for room on the card.
    room: Room,
    /// The pictures still to show of the title's last frame, with their times.
    waiting: VecDeque<(Instant, Shown)>,
    /// The title's last present, and the time between its presents.
    last: Option<Instant>,
    interval: Duration,
    /// The last frame's camera, if the frame before this one was generated to.
    earlier: Option<View>,
    /// Under AMD's swap chain: where it last saw the scene in its back buffer.
    proxy_rect: Option<[i32; 4]>,
    /// The next evaluation starts anew: the frame before it was not given
    /// to the feature.
    anew: bool,
    /// The time between the title's last two presents.
    step: Duration,
    failures: u32,
    /// The first generated picture of the title's last frame, until the card
    /// has made it: the queue and the value of our fence behind it, and the
    /// title's present. The pictures that wait are shown at their steps from
    /// when it is made ([`pacer`]), not from the present: it is shown the
    /// moment it is made, a generation's time after the present, and the
    /// title's own picture, ready long before its time, would otherwise
    /// follow it by that much less than a step (short and long steps in turn).
    anchor: Option<(usize, u64, Instant)>,
    /// With the pacer showing the first generated picture
    /// ([`pacer_unlocked`]): the title's present, for the anchor the pacer
    /// sets once it has shown it.
    anchor_due: Option<Instant>,
    /// FAVELA (13/12, `LARP_FG_COMPUTE`): the first generated picture of the
    /// title's last frame, made on frame generation's own queue and not yet
    /// shown ([`Presenting::show_first`]).
    first: Option<PendingFirst>,
}

/// FAVELA (13/12, `LARP_FG_COMPUTE`): a frame's first generated picture made
/// (or being made) on frame generation's own queue, until it is shown.
struct PendingFirst {
    /// That queue's fence's value behind the evaluations.
    eval: u64,
    /// The pictures they wrote and read.
    pictures: Arc<Pictures>,
    /// The colour without the interface they read.
    hudless: Option<ID3D12Resource>,
    /// What the evaluations name (the pictures, the input copies, the
    /// feature, the colour's lease on its texture): kept until the list
    /// that shows the picture, and puts ours back, has run.
    keep: Box<dyn std::any::Any + Send>,
    /// The title's present.
    since: Instant,
}

// SAFETY: host objects that are free-threaded (a swap chain, fences, lists
// used by whoever took them out of their pool) and plain values.
unsafe impl Send for Presenting {}
// SAFETY: as above.
unsafe impl Send for Own {}
// SAFETY: as above.
unsafe impl Sync for Own {}
// SAFETY: as above.
unsafe impl Send for ShowJob {}
// SAFETY: two integers that name NGX objects, used under `crate::dlss::lock`.
unsafe impl Send for NgxFeature {}
// SAFETY: as above.
unsafe impl Sync for NgxFeature {}

static PRESENTING: Mutex<Option<Presenting>> = Mutex::new(None);

/// Told when [`Presenting::waiting`] gains a picture.
static WAITING: Condvar = Condvar::new();

impl Presenting {
    fn new(host: &Host, swap_chain: &IDXGISwapChain3, window: ([u32; 2], DXGI_FORMAT)) -> Option<Presenting> {
        static MADE: AtomicU64 = AtomicU64::new(0);
        Some(Presenting {
            swap_chain: swap_chain.clone(),
            window,
            own: Arc::new(Own::new(host)?),
            id: MADE.fetch_add(1, Relaxed) + 1,
            made_at: 0,
            pictures: None,
            feature: None,
            refused: None,
            room: Room::default(),
            waiting: VecDeque::new(),
            last: None,
            interval: Duration::from_micros(33_333),
            earlier: None,
            proxy_rect: None,
            anew: true,
            step: Duration::from_micros(33_333),
            failures: 0,
            anchor: None,
            anchor_due: None,
            first: None,
        })
    }

    /// Records with `record` into a list of ours whose last run has
    /// finished (a new one if none has), runs it on the graphics queue and
    /// signals our fence behind it (behind what was shown so far, on the
    /// card, where shows run on a queue of their own). False if there was no
    /// list or it did not run.
    fn run(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        self.run_zoned(host, crate::cardzones::OWN_GENERATION, record)
    }

    /// [`Presenting::run`], its list timed under `zone`
    /// (`LARP_CARD_TIMES_OWN`).
    fn run_zoned(&mut self, host: &Host, zone: &'static str, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        self.own.prune();
        let Some(mut list) = self.own.take(host, ON_GRAPHICS) else { return false };
        let recording = Timed::of(Span::Record);
        let recorded = Own::record(&mut list, Some(zone), record);
        drop(recording);
        if let Err(e) = recorded {
            tracing::warn!(error = %e, "frame generation: a list of ours did not run");
            held(&self.own.queues[ON_GRAPHICS]).lists.push(list);
            return false;
        }
        let _sending = Timed::of(Span::Send);
        // A show the pacer took without the presenting side's lock has sent
        // its list before this one overwrites the pictures it reads: on the
        // swap chain's own queue only that (this list waits for it on the
        // card); on the graphics queue its `Present` too, so this list does
        // not come between the show's list and its flip ([`SHOWING`]).
        let on = show_queue();
        let _showing = pacer_unlocked().then(|| held(if on == ON_PRESENT { &SENDING } else { &SHOWING }));
        let behind = (on == ON_PRESENT).then(|| (ON_PRESENT, self.own.sent()[ON_PRESENT]));
        match self.own.send(host, ON_GRAPHICS, list, behind) {
            Some(value) => {
                self.made_at = value;
                true
            }
            None => false,
        }
    }

    /// Keeps `thing` until the lists of ours sent so far have finished.
    fn retire(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.own.retire(thing);
    }

    /// Under AMD's swap chain (`LARP_FSR_FG_PROXY`): takes FSR's context off it, before a
    /// present without prepared inputs or another context on the same swap chain (larp-amd
    /// a4d98c24). Nothing without it.
    fn pause_fsr_proxy(&self) {
        if let Some(feature) = &self.feature
            && let Of::Fsr(context) = &feature.of
        {
            context.pause_proxy();
        }
    }

    /// `shown`, with what showing it needs now.
    fn job(&self, shown: Shown) -> Option<ShowJob> {
        Some(ShowJob {
            own: self.own.clone(),
            swap_chain: self.swap_chain.clone(),
            window: self.window,
            pictures: self.pictures.clone()?,
            shown,
            made_at: self.made_at,
            first: None,
            proxy_ui: None,
        })
    }

    /// FAVELA (13/12, `LARP_FG_COMPUTE`): shows the first generated picture
    /// of the title's last frame, made on frame generation's own queue, if
    /// it waits ([`Presenting::first`]), by `by` (`at`: a `FIRST_BY_`): its
    /// list waits on the card for the evaluations and puts our pictures
    /// back first; where it does not run, a list that only puts them back
    /// does. The steps of the pictures after it start when the card has
    /// shown it ([`Presenting::anchor`]). Whether one waited.
    fn show_first(&mut self, host: &Host, by: Shower, at: usize) -> bool {
        let Some(first) = self.first.take() else { return false };
        FIRST_PENDING.store(false, Relaxed);
        self.own.prune();
        let job = ShowJob {
            own: self.own.clone(),
            swap_chain: self.swap_chain.clone(),
            window: self.window,
            pictures: first.pictures.clone(),
            shown: Shown::Generated(0),
            made_at: self.made_at,
            first: Some((first.eval, first.hudless.clone())),
            proxy_ui: None,
        };
        let shown = show_job(host, &job, by);
        drop(job);
        if shown.is_none() {
            send_postlude(&self.own, host, &first.pictures, first.hudless.as_ref(), Some(first.eval));
        }
        // Until that list (or the one that put ours back) has run.
        self.own.retire(first.keep);
        FIRST_BY[at].fetch_add(1, Relaxed);
        if let Some((on, value)) = shown {
            self.anchor = pace_from_made().then_some((on, value, first.since));
        }
        true
    }

    /// FAVELA (13/12, `LARP_FG_COMPUTE`): the first generated picture that
    /// waits, if one does, is let go without being shown (the swap chain's
    /// buffers are made again): our pictures are put back all the same.
    fn drop_first(&mut self, host: &Host) {
        let Some(first) = self.first.take() else { return };
        FIRST_PENDING.store(false, Relaxed);
        send_postlude(&self.own, host, &first.pictures, first.hudless.as_ref(), Some(first.eval));
        self.own.retire(first.keep);
        DROPPED.fetch_add(1, Relaxed);
    }

    /// Shows one of our pictures on this thread (the title's): put into the
    /// swap chain's buffer on a list of ours, with the planes over it, then
    /// presented. The queue and value of the list, if it ran.
    fn show(&mut self, host: &Host, shown: Shown, by: Shower) -> Option<(usize, u64)> {
        self.own.prune();
        let job = self.job(shown)?;
        show_job(host, &job, by)
    }

    /// The title's next frame is here: of what still waits, the generated
    /// pictures are let go and the title's own picture is shown now.
    fn catch_up(&mut self, host: &Host) {
        // FAVELA (`LARP_FG_COMPUTE`): a first generated picture that still
        // waits is shown before anything else, never let go
        // ([`catch_up_order`]).
        let waiting = std::mem::take(&mut self.waiting);
        let (shows, dropped) = catch_up_order(self.first.is_some(), waiting);
        DROPPED.fetch_add(dropped, Relaxed);
        for shown in shows {
            match shown {
                Shown::Generated(_) => {
                    self.show_first(host, Shower::Title, FIRST_BY_PRESENT);
                }
                Shown::Kept => {
                    LATE.fetch_add(1, Relaxed);
                    self.show(host, Shown::Kept, Shower::Title);
                }
            }
        }
        self.anchor = None;
        self.anchor_due = None;
    }

    /// Waits until every list of ours has run, a show under way without
    /// the presenting side's lock first (bounded: a removed device never
    /// signals).
    fn wait(&self) {
        let _showing = held(&SHOWING);
        self.own.wait();
    }

    /// Our pictures for a frame of this size and format, with `count`
    /// generated ones, and our copies for the planes `over` it.
    /// `proxy_hudless`: under AMD's swap chain, the colour without the interface, of which the
    /// pictures then hold a copy of their own ([`Pictures::proxy_hudless`]).
    fn pictures_for(
        &mut self,
        size: [u32; 2],
        format: DXGI_FORMAT,
        count: usize,
        over: &[Over],
        proxy_hudless: Option<&ID3D12Resource>,
    ) -> Option<Arc<Pictures>> {
        let key = (size[0], size[1], format.0);
        let (over_descs, over_for): (Vec<_>, Vec<_>) = over.iter().map(|plane| describe(&plane.0.texture)).unzip();
        if let Some(p) = self.pictures.as_ref().filter(|p| {
            p.made_for == key
                && p.generated.len() == count
                && p.over_for == over_for
                && (proxy_hudless.is_none() || p.proxy_hudless.is_some())
        }) {
            return Some(p.clone());
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let kept = texture(&desc, PICTURE_REST)?;
        let generated = (0..count).map(|_| texture(&desc, PICTURE_REST)).collect::<Option<Vec<_>>>()?;
        let proxy_hudless = match proxy_hudless {
            // SAFETY: a live texture of the title's picture before the interface.
            Some(source) => Some(texture(&unsafe { source.GetDesc() }, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE)?),
            None => None,
        };
        // As the title's, less what only its own use needs: a copy is
        // written by copies and read by the draw.
        let over = over_descs
            .into_iter()
            .zip(over)
            .map(|(mut desc, plane)| {
                desc.Alignment = 0;
                desc.Flags = D3D12_RESOURCE_FLAG_NONE;
                Some((texture(&desc, OVER_REST)?, plane.1))
            })
            .collect::<Option<Vec<_>>>()?;
        let made = Arc::new(Pictures { kept, generated, proxy_hudless, over, made_for: key, over_for });
        if let Some(old) = self.pictures.replace(made.clone()) {
            self.retire(Box::new(old));
        }
        Some(made)
    }
}

/// Makes the feature `made` names (NGX's on `list`).
fn make_feature(list: &ID3D12GraphicsCommandList, made: Made) -> Option<Feature> {
    let _zone = larp_tracy::zone!("frame generation: make the feature");
    let (picture, render) = (made.picture, made.render);
    // (What the feature takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the frame generation feature is made");
    let of = match made.generator {
        Generator::Dlss => make_ngx(list, picture, render).map(Of::Ngx),
        Generator::Fsr => match crate::fsrfg::Context::make([picture.0, picture.1], DXGI_FORMAT(picture.2), render, made.flags) {
            Ok(context) => Some(Of::Fsr(context)),
            Err(why) => {
                tracing::error!(
                    picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                    render = format_args!("{}x{}", render[0], render[1]),
                    flags = format_args!("{:#x}", made.flags),
                    "FSR frame generation: {why}; the title's frames are presented as they are"
                );
                None
            }
        },
    };
    memory("right after the frame generation feature is made");
    let of = of?;
    FEATURES[made.generator.index()].fetch_add(1, Relaxed);
    match &of {
        Of::Ngx(_) => tracing::info!(
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            generated_each = generated_each(),
            "DLSS frame generation: feature made"
        ),
        Of::Fsr(context) => {
            *held(&FSR_RUNS) = Some(context.provider.clone());
            tracing::info!(
                picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
                render = format_args!("{}x{}", render[0], render[1]),
                flags = format_args!("{:#x}", made.flags),
                version = %context.provider,
                card_memory_mb = context.memory / (1 << 20),
                "FSR frame generation: context made"
            );
        }
    }
    Some(Feature { of, made_for: made })
}

/// Makes NGX's feature on `list` for pictures of `picture` and inputs of
/// `render`.
fn make_ngx(list: &ID3D12GraphicsCommandList, picture: (u32, u32, i32), render: [u32; 2]) -> Option<NgxFeature> {
    let ngx = crate::dlss::ngx()?;
    let _held = crate::dlss::lock();
    let mut params = std::ptr::null_mut();
    // SAFETY: the export; it writes the map's pointer.
    let result = unsafe { (ngx.allocate)(&mut params) };
    if !succeeded(result) || params.is_null() {
        tracing::error!(result = format_args!("{result:#x}"), "DLSS frame generation: no parameter map");
        return None;
    }
    let map = Map { params, layout: ngx.layout };
    map.set_u32(c"CreationNodeMask", 1);
    map.set_u32(c"VisibilityNodeMask", 1);
    map.set_u32(c"Width", picture.0);
    map.set_u32(c"Height", picture.1);
    map.set_u32(c"DLSSG.BackbufferFormat", picture.2 as u32);
    map.set_u32(c"DLSSG.InternalWidth", render[0]);
    map.set_u32(c"DLSSG.InternalHeight", render[1]);
    map.set_u32(c"DLSSG.DynamicResolution", 0);
    let mut handle = std::ptr::null_mut();
    // SAFETY: an open list of ours, a map of the core's and its out pointer.
    let result = unsafe { (ngx.create)(list.as_raw(), NGX_FEATURE_FRAME_GENERATION, params, &mut handle) };
    if !succeeded(result) || handle.is_null() {
        // SAFETY: a map from `allocate`.
        unsafe { (ngx.destroy)(params) };
        tracing::error!(
            result = format_args!("{result:#x}"),
            picture = format_args!("{}x{} format {}", picture.0, picture.1, picture.2),
            render = format_args!("{}x{}", render[0], render[1]),
            "DLSS frame generation: the feature could not be made; the title's frames are presented as they are"
        );
        // larpcity/larp 791bc32 (#3280): a refusal at any size is the
        // system's, not the picture's: DLSS frame generation is given up for
        // the run (FSR takes over where no generator was named, and the menu
        // says why), as after failed evaluations.
        if refused_at_any_size(result) {
            give_up(
                Generator::Dlss,
                format_args!(
                    "NGX would not make the feature ({result:#x}: {}); check the driver and nvngx_dlssg.dll",
                    if result == 0xBAD0_0001 { "FeatureNotSupported" } else { "FeatureNotFound" }
                ),
            );
        }
        return None;
    }
    static LOADED_SAID: AtomicBool = AtomicBool::new(false);
    crate::ngxfiles::say_loaded("nvngx_dlssg.dll", &LOADED_SAID);
    Some(NgxFeature { handle: handle as usize, params: params as usize })
}

/// Whether NGX's `result` for making the frame generation feature says this
/// system cannot run it at any size or format (`FeatureNotSupported`,
/// `FeatureNotFound`): then it is given up for the run, where other refusals
/// are kept for the pictures they were for, as other ones may be made.
/// (Ported from larpcity/larp 791bc32, #3280, GPL-3.0-or-later.)
fn refused_at_any_size(result: u32) -> bool {
    matches!(result, 0xBAD0_0001 | 0xBAD0_0004)
}

#[cfg(test)]
mod refused_tests {
    use super::{NO_UPSCALER, no_upscaler, refused_at_any_size};

    /// #4191: with no FSR runtime the menu said only that the layer does
    /// not answer the title's upscaler, not that the runtime is missing.
    #[test]
    fn a_generator_not_prepared_says_why_its_runtime_is_not_there() {
        let said = no_upscaler(Some("no fsr/amd_fidelityfx_loader_dx12.dll"));
        assert!(said.starts_with("its runtime is not there (no fsr/amd_fidelityfx_loader_dx12.dll)"), "{said}");
        assert_eq!(no_upscaler(None), NO_UPSCALER);
    }

    #[test]
    fn dlss_is_given_up_only_where_ngx_refuses_the_feature_at_any_size() {
        // FeatureNotSupported, FeatureNotFound.
        assert!(refused_at_any_size(0xBAD0_0001));
        assert!(refused_at_any_size(0xBAD0_0004));
        // A success, and refusals of a picture's size, format or memory.
        for result in [0x1, 0xBAD0_0000, 0xBAD0_0005, 0xBAD0_000D, 0xBAD0_000E] {
            assert!(!refused_at_any_size(result), "{result:#x}");
        }
    }
}

/// What one of NGX's evaluations is told, besides its index.
struct Evaluation<'a> {
    feature: &'a NgxFeature,
    pictures: &'a Pictures,
    inputs: &'a Inputs,
    view: &'a View,
    clip_to_earlier: [[f32; 4]; 4],
    earlier_to_clip: [[f32; 4]; 4],
    reset: bool,
    count: u32,
    /// The colour without the interface (`crate::hudless`), read as
    /// `DLSSG.HUDLess`; none: the input stays empty.
    hudless: Option<&'a ID3D12Resource>,
    /// FAVELA (13/12, `LARP_FG_BARS=1`): the picture inside the title's
    /// cinema bars, where DLSS-G runs (`crate::bars::for_ngx`), and whether
    /// the subrects are given at all (the switch on; else as before).
    bars: Option<&'a crate::bars::Crop>,
    subrects: bool,
}

/// Evaluates NGX's generated frame `index` (from 1) on `list`; the result
/// code.
fn evaluate(list: &ID3D12GraphicsCommandList, e: &Evaluation, index: u32) -> u32 {
    let Some(ngx) = crate::dlss::ngx() else { return 0xBAD0_0000 };
    let map = Map { params: e.feature.params as *mut Params, layout: ngx.layout };
    let (inputs, view) = (e.inputs, e.view);
    let mut to_clip = single(&view.to_clip);
    let mut from_clip = single(&view.from_clip);
    let (mut clip_to_earlier, mut earlier_to_clip) = (e.clip_to_earlier, e.earlier_to_clip);
    let (mut fov, mut aspect) = (view.fov, view.aspect);
    // FAVELA (13/12): with the title's bars, the camera of the picture
    // between them (`crate::bars::Crop`).
    if let Some(crop) = e.bars {
        to_clip = crop.to_clip(&to_clip);
        from_clip = crop.from_clip(&from_clip);
        clip_to_earlier = crop.clip_to_clip(&clip_to_earlier);
        earlier_to_clip = crop.clip_to_clip(&earlier_to_clip);
        fov = crop.fov(fov);
        aspect = crop.aspect(aspect);
    }
    let identity = single(&[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);
    let [right, up, forward, at] = view.axes();
    // (In clip space, the jitter is over the picture's size where there are bars.)
    let rendered = e.bars.map_or(inputs.render, |c| [c.depth.width, c.depth.height]);
    let (width, height) = (rendered[0].max(1) as f32, rendered[1].max(1) as f32);
    // A NaN or an infinity the title passed never reaches DLSS-G (`crate::dlss::sanitize_jitter`,
    // Androtim/MiniXS c7ae275, PR #490); a zero scale is 1.0 as before.
    let (jitter, vectors_scale) = (crate::dlss::sanitize_jitter(inputs.jitter), crate::dlss::sanitize_mv_scale(inputs.vectors_scale));
    let _held = crate::dlss::lock();
    map.set_resource(c"DLSSG.Backbuffer", e.pictures.kept.as_raw());
    map.set_resource(c"DLSSG.MVecs", inputs.copies.vectors.as_raw());
    map.set_resource(c"DLSSG.Depth", inputs.copies.depth.as_raw());
    map.set_resource(
        c"DLSSG.HUDLess",
        e.hudless.map_or(std::ptr::null_mut(), |t| t.as_raw() as *mut c_void),
    );
    map.set_resource(c"DLSSG.UI", std::ptr::null_mut());
    map.set_resource(c"DLSSG.UIAlpha", std::ptr::null_mut());
    map.set_resource(c"DLSSG.BidirectionalDistortionField", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputInterpolated", e.pictures.generated[index as usize - 1].as_raw());
    map.set_resource(c"DLSSG.OutputReal", std::ptr::null_mut());
    map.set_resource(c"DLSSG.OutputDisableInterpolation", std::ptr::null_mut());
    map.set_u32(c"DLSSG.MultiFrameCount", e.count);
    map.set_u32(c"DLSSG.MultiFrameIndex", index);
    map.set_pointer(c"DLSSG.CameraViewToClip", to_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToCameraView", from_clip.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToLensClip", identity.as_ptr().cast());
    map.set_pointer(c"DLSSG.ClipToPrevClip", clip_to_earlier.as_ptr().cast());
    map.set_pointer(c"DLSSG.PrevClipToClip", earlier_to_clip.as_ptr().cast());
    // The upscaler's jitter is in render pixels; in clip space as the title
    // gives it to its shaders: twice it, with y down, over the size.
    // FAVELA: `LARP_FG_NGX_JITTER_PX=1`: in render pixels as it came, as
    // Streamline documents `jitterOffset` and passes it on to the same NGX
    // feature (halo test, 12/12; only weighs with `MvecJittered`).
    let jitter_given = ngx_jitter(jitter, [width, height], ngx_jitter_in_pixels());
    map.set_f32(c"DLSSG.JitterOffsetX", jitter_given[0]);
    map.set_f32(c"DLSSG.JitterOffsetY", jitter_given[1]);
    map.set_f32(c"DLSSG.MvecScaleX", vectors_scale[0]);
    map.set_f32(c"DLSSG.MvecScaleY", vectors_scale[1]);
    map.set_f32(c"DLSSG.CameraPinholeOffsetX", 0.0);
    map.set_f32(c"DLSSG.CameraPinholeOffsetY", 0.0);
    for (names, v) in [
        ([c"DLSSG.CameraPosX", c"DLSSG.CameraPosY", c"DLSSG.CameraPosZ"], at),
        ([c"DLSSG.CameraUpX", c"DLSSG.CameraUpY", c"DLSSG.CameraUpZ"], up),
        ([c"DLSSG.CameraRightX", c"DLSSG.CameraRightY", c"DLSSG.CameraRightZ"], right),
        ([c"DLSSG.CameraFwdX", c"DLSSG.CameraFwdY", c"DLSSG.CameraFwdZ"], forward),
    ] {
        for (name, value) in names.into_iter().zip(v) {
            map.set_f32(name, value);
        }
    }
    map.set_f32(c"DLSSG.CameraNear", view.near);
    map.set_f32(c"DLSSG.CameraFar", view.far);
    map.set_f32(c"DLSSG.CameraFOV", fov);
    map.set_f32(c"DLSSG.CameraAspectRatio", aspect);
    map.set_u32(c"DLSSG.ColorBuffersHDR", u32::from(colour_is_hdr(e.pictures.made_for.2, hdr_flag() && crate::hdr::hdr_active())));
    map.set_u32(c"DLSSG.DepthInverted", u32::from(inputs.depth_inverted));
    map.set_u32(c"DLSSG.CameraMotionIncluded", 1);
    map.set_u32(c"DLSSG.Reset", u32::from(e.reset && index == 1));
    map.set_u32(c"DLSSG.NotRenderingGameFrames", 0);
    map.set_u32(c"DLSSG.OrthoProjection", 0);
    map.set_u32(c"DLSSG.MvecDilated", 0);
    map.set_u32(c"DLSSG.MvecJittered", u32::from(inputs.vectors_jittered));
    map.set_u32(c"DLSSG.MenuDetectionEnabled", 0);
    // The title's textures may be larger than the part a frame uses.
    // FAVELA (13/12): with the title's bars, the picture between them.
    use crate::bars::Rect;
    let (vectors_part, depth_part) = e.bars.map_or((Rect::whole(inputs.vectors_size), Rect::whole(inputs.render)), |c| (c.vectors, c.depth));
    let mut parts = vec![
        ([c"DLSSG.MVecsSubrectBaseX", c"DLSSG.MVecsSubrectBaseY"], [c"DLSSG.MVecsSubrectWidth", c"DLSSG.MVecsSubrectHeight"], vectors_part),
        ([c"DLSSG.DepthSubrectBaseX", c"DLSSG.DepthSubrectBaseY"], [c"DLSSG.DepthSubrectWidth", c"DLSSG.DepthSubrectHeight"], depth_part),
    ];
    // FAVELA (13/12, `LARP_FG_BARS=1`): DLSS-G reads and writes the picture
    // alone (the whole frame where there are no bars); the bars of the
    // generated frames are the title's (`copy_bars`).
    if e.subrects {
        let made = e.pictures.made_for;
        let picture = e.bars.map_or(Rect::whole([made.0, made.1]), |c| c.back);
        parts.push((
            [c"DLSSG.InputBackbufferSubrectBaseX", c"DLSSG.InputBackbufferSubrectBaseY"],
            [c"DLSSG.InputBackbufferSubrectWidth", c"DLSSG.InputBackbufferSubrectHeight"],
            picture,
        ));
        parts.push((
            [c"DLSSG.OutputInterpolatedSubrectBaseX", c"DLSSG.OutputInterpolatedSubrectBaseY"],
            [c"DLSSG.OutputInterpolatedSubrectWidth", c"DLSSG.OutputInterpolatedSubrectHeight"],
            picture,
        ));
        if e.hudless.is_some() {
            parts.push((
                [c"DLSSG.HUDLessSubrectBaseX", c"DLSSG.HUDLessSubrectBaseY"],
                [c"DLSSG.HUDLessSubrectWidth", c"DLSSG.HUDLessSubrectHeight"],
                picture,
            ));
        }
    }
    for (base, size, part) in parts {
        map.set_u32(base[0], part.left);
        map.set_u32(base[1], part.top);
        map.set_u32(size[0], part.width);
        map.set_u32(size[1], part.height);
    }
    // SAFETY: an open list of ours, a live feature and its map; the
    // matrices the map points to live until the call returns.
    unsafe { (ngx.evaluate)(list.as_raw(), e.feature.handle as *const c_void, map.params, std::ptr::null()) }
}

/// FAVELA (13/12): the picture NGX's DLSS-G was told last (`None`: the
/// whole frame), and changes of it for the proof line's pace.
static NGX_BARS: Mutex<Option<crate::bars::Rect>> = Mutex::new(None);
static NGX_BARS_CHANGES: AtomicU64 = AtomicU64::new(0);

/// FAVELA (13/12, `LARP_FG_BARS=1`): whether the picture DLSS-G runs on
/// changed from the last frame's (said under `larp_gpu::host`: the first
/// twenty changes, then one in a hundred), for pictures of `size`.
fn ngx_bars_changed(bars: Option<&crate::bars::Crop>, size: [u32; 2]) -> bool {
    let now = bars.map(|c| c.back);
    let mut last = held(&NGX_BARS);
    if *last == now {
        return false;
    }
    *last = now;
    drop(last);
    let n = NGX_BARS_CHANGES.fetch_add(1, Relaxed) + 1;
    if n <= 20 || n.is_multiple_of(100) {
        let [w, h] = size;
        match bars {
            Some(c) => tracing::info!(
                target: "larp_gpu::host",
                "frame generation (NGX): cinema bars: DLSS-G runs on {} of {w}x{h} (depth {}, motion vectors {}), the \
                 bars copied from the title's frame (LARP_FG_BARS=1, change {n})",
                c.back,
                c.depth,
                c.vectors
            ),
            None => tracing::info!(
                target: "larp_gpu::host",
                "frame generation (NGX): DLSS-G runs on the whole frame again ({w}x{h}, change {n})"
            ),
        }
    }
    true
}

/// FAVELA (13/12): the parts of `from` (the title's texture, readable by a
/// copy) outside `picture` copied into each of `to` (generated frames of
/// the same `size` and format, in their state of rest), recorded on `list`.
///
/// # Safety
/// An open list of ours; live textures, `from` in a state a copy reads.
unsafe fn copy_bars(list: &ID3D12GraphicsCommandList, from: &ID3D12Resource, to: &[ID3D12Resource], picture: crate::bars::Rect, size: [u32; 2]) {
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_BOX, D3D12_TEXTURE_COPY_LOCATION, D3D12_TEXTURE_COPY_LOCATION_0, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
    };
    let parts = crate::bars::outside(picture, size);
    if parts.is_empty() {
        return;
    }
    let at = |texture: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer the location never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let source = at(from);
    for texture in to {
        let dest = at(texture);
        // SAFETY: the caller's list and textures; the copies stay inside both.
        unsafe {
            list.ResourceBarrier(&[transition(texture, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
            for r in &parts {
                let part = D3D12_BOX { left: r.left, top: r.top, front: 0, right: r.right(), bottom: r.bottom(), back: 1 };
                list.CopyTextureRegion(&dest, r.left, r.top, 0, &source, Some(&part));
            }
            list.ResourceBarrier(&[transition(texture, D3D12_RESOURCE_STATE_COPY_DEST, PICTURE_REST)]);
        }
    }
}

/// `LARP_FG_HDR_FLAG=1` (off: not compared on a screen yet): DLSS-G is told
/// of HDR where the picture is HDR10, too; without it, only where the
/// picture is in half floats, which our HDR never is. That NVIDIA's flag
/// means the output's state is PengVIn's reading (`dlssg.rs`, 868b0c82;
/// GPL-3.0-or-later). Read once.
fn hdr_flag() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FG_HDR_FLAG");
        if on {
            tracing::info!("frame generation (NGX): DLSS-G is told of HDR10 pictures (LARP_FG_HDR_FLAG=1)");
        }
        on
    })
}

/// Whether DLSS-G is told that pictures of `format` are HDR; `hdr10`: HDR is
/// on now (`crate::hdr`) and counts.
fn colour_is_hdr(format: i32, hdr10: bool) -> bool {
    format == DXGI_FORMAT_R16G16B16A16_FLOAT.0 || hdr10 && format == DXGI_FORMAT_R10G10B10A2_UNORM.0
}

#[test]
fn only_an_hdr_picture_is_told_as_one() {
    assert!(colour_is_hdr(DXGI_FORMAT_R16G16B16A16_FLOAT.0, false));
    assert!(colour_is_hdr(DXGI_FORMAT_R10G10B10A2_UNORM.0, true) && !colour_is_hdr(DXGI_FORMAT_R10G10B10A2_UNORM.0, false));
    // DXGI_FORMAT_R8G8B8A8_UNORM: never.
    assert!(!colour_is_hdr(28, true));
}

/// FAVELA: `LARP_FG_NGX_JITTER_PX=1`: our NGX path gives DLSS-G the jitter
/// in render pixels, as it came, instead of in clip space (off unless set).
/// Read once.
fn ngx_jitter_in_pixels() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FG_NGX_JITTER_PX");
        if on {
            tracing::info!("frame generation (NGX): the jitter goes to DLSS-G in render pixels (LARP_FG_NGX_JITTER_PX=1)");
        }
        on
    })
}

/// FAVELA: `DLSSG.JitterOffset` for the upscaler's `jitter` (render pixels)
/// at a render size of `size`: in clip space, twice it with y down over the
/// size (as before), or as it came (`pixels`).
fn ngx_jitter(jitter: [f32; 2], size: [f32; 2], pixels: bool) -> [f32; 2] {
    if pixels { jitter } else { [2.0 * jitter[0] / size[0], -2.0 * jitter[1] / size[1]] }
}

#[cfg(test)]
#[test]
fn ngx_jitter_is_clip_space_unless_pixels_are_asked() {
    assert_eq!(ngx_jitter([0.5, -0.25], [2560.0, 1440.0], true), [0.5, -0.25]);
    let clip = ngx_jitter([0.5, -0.25], [2560.0, 1440.0], false);
    assert!((clip[0] - 1.0 / 2560.0).abs() < 1e-9 && (clip[1] - 0.5 / 1440.0).abs() < 1e-9, "{clip:?}");
}

/// A plane the title lays over its picture (a title texture's host copy)
/// and the format it is read in.
pub(crate) type Over<'a> = (&'a crate::resource::HostTexture, DXGI_FORMAT);

/// FAVELA (13/12, `LARP_FG_BARS=1`): the title's cinema bars to copy into
/// the first `each` generated frames, outside `picture`, in frames of `size`.
#[derive(Clone, Copy)]
struct Bars {
    picture: crate::bars::Rect,
    size: [u32; 2],
    each: u32,
}

/// Records the copy of the title's picture `shown` into our kept one, and of
/// the planes `over` it into ours, leaving the kept one where the
/// evaluations read it (`NON_PIXEL_SHADER_RESOURCE`) and the planes' copies
/// at rest.
///
/// # Safety
/// An open list of ours on the graphics queue; the title's textures, read
/// where the layouts they have hold a copy's read or bracketed to where one
/// does (`crate::barriers::bracket`); our pictures at rest.
unsafe fn record_picture_copy(
    list: &ID3D12GraphicsCommandList,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    pictures: &Pictures,
    bars: Option<Bars>,
) {
    // SAFETY: as the caller says.
    unsafe {
        let (mut read, mut unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
        for plane in over {
            let (there, from) = crate::barriers::bracket(plane.0, crate::barriers::ACCESS_COPY_SOURCE);
            read.extend(there);
            unread.extend(from);
        }
        crate::barriers::record_textures(list, &read);
        list.ResourceBarrier(&[transition(&pictures.kept, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
        list.CopyResource(&pictures.kept, &shown.texture);
        for ((ours, _), plane) in pictures.over.iter().zip(over) {
            list.ResourceBarrier(&[transition(ours, OVER_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(ours, &plane.0.texture);
            list.ResourceBarrier(&[transition(ours, D3D12_RESOURCE_STATE_COPY_DEST, OVER_REST)]);
        }
        // FAVELA (13/12): as the graphics queue's path, DLSS-G writes the
        // picture alone and the bars of the generated frames are the title's.
        if let Some(b) = bars {
            let used = pictures.generated.len().min(b.each as usize);
            copy_bars(list, &shown.texture, &pictures.generated[..used], b.picture, b.size);
        }
        crate::barriers::record_textures(list, &unread);
        list.ResourceBarrier(&[transition(
            &pictures.kept,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
        )]);
    }
}

/// FAVELA (13/12, `LARP_FG_COMPUTE`): what [`generate_on_compute`] is given
/// of a frame, as [`present`] made it.
struct OnCompute {
    wanted: Made,
    pictures: Arc<Pictures>,
    inputs: Inputs,
    view: View,
    earlier: View,
    reset: bool,
    feature: Option<Arc<Feature>>,
    each: u32,
    hudless: Option<crate::hudless::HudlessCopy>,
    now: Instant,
    /// The title's cinema bars where DLSS-G runs between them, and whether
    /// the subrects are given at all (as [`Evaluation`]).
    bars: Option<crate::bars::Crop>,
    subrects: bool,
    size: [u32; 2],
}

/// FAVELA (13/12, `LARP_FG_COMPUTE`, [`fg_compute`]): the frame of `f`,
/// generated by DLSS with the evaluations on frame generation's own queue:
/// the title's picture copied on the graphics queue (the prelude), the
/// evaluations on our compute queue behind it, and the first generated
/// picture left to be shown behind the title's next graphics submissions
/// ([`after_title_graphics_submit`]); the others and the title's own wait
/// for the pacer as before. What [`present`] returns.
fn generate_on_compute(p: &mut Presenting, host: &Host, shown: &crate::resource::HostTexture, over: &[Over], f: OnCompute) -> bool {
    let OnCompute { wanted, pictures, inputs, view, earlier, reset, feature, each, hudless, now, bars, subrects, size } = f;
    let generator = wanted.generator;
    let failed = &FAILED[generator.index()];
    let hudless_texture = hudless.as_ref().map(|h| h.texture.clone());
    // The prelude: the picture's copy, and ours readied for the evaluations.
    let ran = p.run_zoned(host, crate::cardzones::OWN_PRELUDE, |list| {
        // SAFETY: an open list of ours on the graphics queue; the title's
        // textures as [`record_picture_copy`] needs them; ours at rest.
        unsafe {
            // (No feature yet: the evaluations' list makes NGX's below, as the
            // generator here is DLSS's ([`plan_for`]); its first frame gets the
            // title's bars too, as the graphics queue's path, which makes the
            // feature before its copy.)
            let copied_bars = bars
                .filter(|_| feature.as_ref().is_none_or(|f| matches!(f.of, Of::Ngx(_))))
                .map(|crop| Bars { picture: crop.back, size, each });
            record_picture_copy(list, shown, over, &pictures, copied_bars);
            record_prelude_states(list, &pictures, hudless_texture.as_ref());
        }
    });
    if !ran {
        // Nothing of ours ran (our pictures are as they were): the caller's
        // copy shows the frame.
        p.retire(Box::new((pictures, inputs.copies.clone(), feature, hudless)));
        give_up(generator, format_args!("a list of ours did not run"));
        failed.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
        return false;
    }
    let copied = p.made_at;
    // The evaluations, on a list of frame generation's own queue; the
    // feature made on it at the first frame.
    let mut feature = feature;
    let mut made = None;
    let mut failure: Option<String> = None;
    let sent = match p.own.take(host, ON_COMPUTE) {
        None => None,
        Some(mut list) => {
            let recording = Timed::of(Span::Record);
            let recorded = Own::record(&mut list, Some(crate::cardzones::OWN_GENERATION), |list| {
                if feature.is_none() {
                    made = Some(make_feature(list, wanted).map(Arc::new));
                    feature = made.clone().flatten();
                }
                match feature.as_deref().map(|f| &f.of) {
                    Some(Of::Ngx(ngx)) => {
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier: single(&view.clip_to_clip_of(&earlier)),
                            earlier_to_clip: single(&earlier.clip_to_clip_of(&view)),
                            reset,
                            count: each,
                            hudless: hudless_texture.as_ref(),
                            bars: bars.as_ref(),
                            subrects,
                        };
                        let _evaluating = Timed::of(Span::Evaluate);
                        for index in 1..=each {
                            COMPUTE_EVALUATIONS.fetch_add(1, Relaxed);
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                COMPUTE_REFUSED.fetch_add(1, Relaxed);
                                failure = Some(format!("an evaluation on its list returned {result:#x}"));
                                break;
                            }
                        }
                    }
                    Some(Of::Fsr(_)) => failure = Some("FSR's context is not evaluated there".to_owned()),
                    None => {}
                }
            });
            drop(recording);
            match recorded {
                Ok(()) if feature.is_some() && failure.is_none() => {
                    let _sending = Timed::of(Span::Send);
                    p.own.send(host, ON_COMPUTE, list, Some((ON_GRAPHICS, copied)))
                }
                outcome => {
                    if let Err(e) = outcome {
                        failure.get_or_insert_with(|| format!("its list could not be recorded ({e})"));
                    }
                    held(&p.own.queues[ON_COMPUTE]).lists.push(list);
                    None
                }
            }
        }
    };
    let Some(eval) = sent else {
        // Off for the rest of the run, the evaluations back on the graphics
        // queue from the next frame; this one is shown as it is, from our
        // copy, with ours put back first (no wait: nothing ran on our queue).
        if made.as_ref().is_some_and(Option::is_none) {
            COMPUTE_REFUSED.fetch_add(1, Relaxed);
        }
        let why = failure.unwrap_or_else(|| {
            if feature.is_none() { "NGX made no feature on its list".to_owned() } else { "its list did not run".to_owned() }
        });
        fall_back(format_args!("{why}"));
        send_postlude(&p.own, host, &pictures, hudless_texture.as_ref(), None);
        p.retire(Box::new((pictures, inputs.copies.clone(), feature, hudless)));
        // A feature made on a list that never ran is not used, nor the one
        // before: the graphics queue's list makes its own.
        if let Some(Some(new)) = made {
            p.retire(Box::new(new));
        }
        if let Some(old) = p.feature.take() {
            p.retire(Box::new(old));
        }
        failed.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
        p.show(host, Shown::Kept, Shower::Title);
        return true;
    };
    if let Some(Some(new)) = made
        && let Some(old) = p.feature.replace(new)
    {
        p.retire(Box::new(old));
    }
    p.failures = 0;
    p.anew = false;
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    // The first generated picture waits for the title's next graphics
    // submissions (or the pacer, or the next present); the others and the
    // title's own at even steps of its frame time, from when the card has
    // shown the first ([`Presenting::show_first`]).
    p.first = Some(PendingFirst {
        eval,
        pictures: pictures.clone(),
        hudless: hudless_texture,
        keep: Box::new((pictures, inputs.copies.clone(), feature, hudless)),
        since: now,
    });
    FIRST_PENDING.store(true, Relaxed);
    let step = p.interval / (each + 1);
    for k in 1..each {
        p.waiting.push_back((now + step * k, Shown::Generated(k as usize)));
    }
    p.waiting.push_back((now + step * each, Shown::Kept));
    true
}

/// `generator` goes off at the title's next present ([`switch`]) and stays
/// off: what failed would fail again.
fn give_up(generator: Generator, why: std::fmt::Arguments) {
    if GAVE_UP[generator.index()].set(why.to_string()).is_ok() {
        let after = if ASKED_GENERATOR.load(Relaxed) == 0 {
            "the other generator takes over where it can"
        } else {
            "the title's frames are presented as they are"
        };
        tracing::error!("{} frame generation is off for the rest of the run: {why}; {after}", generator.name());
    }
}

/// FAVELA (13/12, `LARP_FG_BACKEND_LIVE=1`): the swap chain is about to be
/// let go for the other frame generation backend (`crate::host`'s present,
/// `crate::slfg::swap_due`): ours is let go as at its off (what waits shown,
/// our lists finished), and with it its hold on the swap chain and its
/// feature; where frame generation is still asked for, the next present
/// on ours makes it anew on the new swap chain. Nothing where ours is off.
pub(crate) fn let_go(host: &Host) {
    let taken = held(&PRESENTING).take();
    let Some(mut p) = taken else { return };
    p.catch_up(host);
    p.wait();
    drop(p);
    forget_inputs();
    GENERATED_EACH.store(0, Relaxed);
    RUNNING.store(0, Relaxed);
    tracing::info!("frame generation: ours let go for the other backend (LARP_FG_BACKEND_LIVE=1)");
}

/// Inputs gathered so far are let go: no present takes them.
fn forget_inputs() {
    held(&PENDING).clear();
    PENDING_ANY.store(false, Relaxed);
    *held(&SUBMITTED) = None;
    *held(&COPIES) = None;
    held(&RING).clear();
}

/// Takes up `wanted`, the generator and count asked for, at this present
/// of the title's where they are not the ones in use (the module's comment
/// says what each change does); the count in use after.
fn switch(
    presenting: &mut Option<Presenting>,
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    window: ([u32; 2], DXGI_FORMAT),
    (generator, wanted): (Generator, u32),
) -> u32 {
    let current = generated_each();
    if wanted == current && (wanted == 0 || running() == Some(generator)) {
        return current;
    }
    // (dynamic frame generation said why its count changed: `follow`)
    let quiet = dynamic_asked() && current != 0 && wanted != 0 && running() == Some(generator);
    if wanted == 0 {
        if let Some(mut p) = presenting.take() {
            // The last frame's own picture before the caller presents this
            // one; then nothing of ours runs when all of it is released.
            p.catch_up(host);
            p.pause_fsr_proxy();
            p.wait();
        }
        forget_inputs();
        GENERATED_EACH.store(0, Relaxed);
        RUNNING.store(0, Relaxed);
        tracing::info!("frame generation: off; the title's frames are presented as they are");
        return 0;
    }
    match presenting {
        // Dynamic frame generation's count only: DLSS takes another count of
        // frames at any frame, with the history it has (no reset), and the
        // pictures are made for the most it may give (`present`).
        Some(_) if quiet => {}
        Some(p) => {
            if crate::fsrfg::proxy() {
                p.pause_fsr_proxy();
            }
            p.anew = true;
            p.earlier = None;
            p.failures = 0;
        }
        None => {
            // Of frames before it was on, and maybe of one long before.
            forget_inputs();
            let Some(made) = Presenting::new(host, swap_chain, window) else {
                give_up(generator, format_args!("no fence"));
                return 0;
            };
            *presenting = Some(made);
            static PACER: Once = Once::new();
            PACER.call_once(|| {
                let _ = std::thread::Builder::new().name("larp-frame-pacer".into()).spawn(pacer);
            });
        }
    }
    GENERATED_EACH.store(wanted, Relaxed);
    RUNNING.store(generator.index() as u32 + 1, Relaxed);
    if quiet {
        tracing::debug!(generated_each = wanted, "{} frame generation: {wanted} generated to each frame of the title", generator.name());
    } else {
        tracing::info!(
            generated_each = wanted,
            "{} frame generation: on, {wanted} generated to each frame of the title ({}x)",
            generator.name(),
            wanted + 1
        );
    }
    wanted
}

/// The title presents `shown` (a title texture's host copy of `size`)
/// with the planes `over` it, in a window of `window`; `format` is the
/// swap chain's, which fits `shown`. True: its picture is shown by us,
/// after the frames generated before it. False: the caller presents it as
/// it always did (`plain`: it has to, the frame is read back at once), and
/// nothing of ours waits to be shown.
pub(crate) fn present(
    host: &Host,
    swap_chain: &IDXGISwapChain3,
    shown: &crate::resource::HostTexture,
    over: &[Over],
    size: [u32; 2],
    window: [u32; 2],
    format: DXGI_FORMAT,
    plain: bool,
) -> bool {
    // The frame's colour without the interface: this present's texture joins the
    // ring of textures the title presents, and the first copy submitted for it
    // since its last present, if any, is it (`crate::hudless`). Consumed
    // here whether or not this frame is generated: a copy of an earlier
    // frame's composite is never taken for a later one's.
    let hudless = crate::hudless::presented(&shown.texture);
    if dynamic_asked() {
        if asked() == DYNAMIC_NVIDIA {
            nvidia_dynamic_is_ours();
        }
        follow();
    }
    let target = wanted();
    if target.1 == 0 && generated_each() == 0 {
        // Off, and nothing of ours is left. FAVELA: the frame's inputs go to
        // Frame Warp, at the caller's copy of the picture.
        if crate::framewarp::wants_inputs() {
            offer_for_warp(hudless);
        }
        return false;
    }
    let _title = Timed::of(Span::Title);
    let locking = Timed::of(Span::TitleLock);
    let mut presenting = held(&PRESENTING);
    drop(locking);
    let _zone = larp_tracy::zone!("frame generation: present");
    let each = switch(&mut presenting, host, swap_chain, (window, format), target);
    if each == 0 {
        return false;
    }
    let generator = target.0;
    // FSR under AMD's swap chain (`LARP_FSR_FG_PROXY=1`, larp-amd 72e34e07 and a4d98c24): its
    // context is sized by the composed back buffer and generates inside the scene's viewport
    // there; the swap chain generates and paces, the layer only configures, prepares and
    // presents the title's own picture.
    let amd_path = generator == Generator::Fsr && crate::fsrfg::proxy();
    let Some(p) = presenting.as_mut() else { return false };
    if p.swap_chain != *swap_chain {
        p.swap_chain = swap_chain.clone();
    }
    // What still waits is shown in the window as it was when it was made.
    p.catch_up(host);
    // FAVELA (`LARP_FG_COMPUTE`): the title's graphics submissions are
    // counted anew from here ([`after_title_graphics_submit`]).
    SINCE_PRESENT.reset();
    p.window = (window, format);
    TITLE_FRAMES.fetch_add(1, Relaxed);
    let now = Instant::now();
    if let Some(last) = p.last.replace(now) {
        p.step = now.duration_since(last);
        // Half the last step and half the one before: one long frame does
        // not double the next frame's steps.
        let step = clamp_step(p.step);
        p.interval = (p.interval + step) / 2;
    }
    let inputs = take_submitted();
    // Why this frame is presented as it is, if it is.
    let aside = |p: &mut Presenting, counter: &AtomicU64| {
        counter.fetch_add(1, Relaxed);
        p.anew = true;
        p.earlier = None;
        // Under AMD's swap chain the caller presents a frame without prepared inputs: FSR's
        // context goes off that swap chain first, or it would generate from the last frame's
        // inputs and draw the last frame's interface over this one (larp-amd a4d98c24).
        if amd_path {
            p.pause_fsr_proxy();
        }
        // The caller presents it: after a show the pacer has under way
        // without the presenting side's lock.
        if pacer_unlocked() {
            drop(held(&SHOWING));
        }
        false
    };
    if plain {
        return aside(p, &STEPPED_ASIDE);
    }
    let Some(inputs) = inputs else { return aside(p, &NO_INPUTS) };
    let Some(view) = inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs)) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                camera = ?inputs.camera,
                planes = ?inputs.planes,
                fov = inputs.fov,
                "frame generation: the title's viewport record is not the camera of its upscaler dispatch (no \
                 record, axes not of length one and at right angles, or other planes or field of view); such frames \
                 are presented as they are (said once; counted)"
            );
        }
        return aside(p, &NO_CAMERA);
    };
    {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::debug!(
                camera = ?inputs.camera,
                render = format_args!("{}x{}", inputs.render[0], inputs.render[1]),
                motion_vectors = format_args!("{}x{} scale {} {}", inputs.vectors_size[0], inputs.vectors_size[1], inputs.vectors_scale[0], inputs.vectors_scale[1]),
                jitter = format_args!("{} {}", inputs.jitter[0], inputs.jitter[1]),
                depth_inverted = inputs.depth_inverted,
                picture = format_args!("{}x{} format {}", size[0], size[1], format.0),
                window = format_args!("{}x{}", window[0], window[1]),
                planes_over = over.len(),
                "frame generation: the first frame with inputs"
            );
        }
    }
    let failed = &FAILED[generator.index()];
    let proxy_viewport = if amd_path { crate::planes::aspect_viewport(window) } else { None };
    let (display_size, rect) =
        crate::fsrfg::frame_geometry([size[0], size[1]], amd_path.then_some(window), proxy_viewport);
    let picture = (display_size[0], display_size[1], format.0);
    let wanted = Made {
        generator,
        picture,
        render: inputs.render,
        flags: match generator {
            Generator::Dlss => 0,
            Generator::Fsr => {
                crate::fsrfg::flags(inputs.depth_inverted, inputs.vectors_jittered, inputs.vectors_at_output, format)
            }
        },
    };
    if p.refused == Some(wanted) {
        return aside(p, failed);
    }
    // Dynamic frame generation: pictures for the most the generator gives,
    // made once, not again at each change of its count; `each` of them used.
    let made_for = match OFFERED[generator.index()].get() {
        Some(Ok(most)) if dynamic_asked() => (*most).max(each),
        _ => each,
    };
    // Under AMD's swap chain: the colour without the interface only where it matches the
    // composed back buffer; the layer's panels prepared for its present callback; and what that
    // callback still reads of the last frame finished before ours are written again.
    let hudless = hudless.filter(|_| !amd_path || (over.is_empty() && [size[0], size[1]] == display_size && proxy_viewport.is_none()));
    let proxy_panels = if amd_path && crate::overlay::shown() {
        crate::overlay::prepare(host, format, window[0], window[1])
    } else {
        None
    };
    if amd_path && let Err(result) = crate::fsrfg::finish_interface(proxy_panels.as_ref()) {
        give_up(generator, format_args!("AMD's swap chain could not finish the last frame's interface (FidelityFX {result})"));
        return aside(p, failed);
    }
    let made_for = if amd_path { 0 } else { made_for };
    let proxy_hudless_source = if amd_path { hudless.as_ref().map(|h| &h.texture) } else { None };
    let frame = TITLE_FRAMES_SEEN.fetch_add(1, Relaxed);
    if p.room.waits(frame) {
        return aside(p, failed);
    }
    NO_ROOM.set(false);
    let Some(pictures) = p.pictures_for(size, format, made_for as usize, over, proxy_hudless_source) else {
        if NO_ROOM.get() && room_retry() && p.room.refused(frame) {
            if p.room.refused == 1 {
                tracing::warn!(
                    "frame generation: no video memory for our pictures: the title's frames are presented as they are, and it is asked for again \
                     every {ROOM_PAUSE} frames, {ROOM_TRIES} times (LARP_FG_ROOM_RETRY)"
                );
            }
            return aside(p, failed);
        }
        give_up(generator, format_args!("no textures for the generated frames"));
        return aside(p, failed);
    };
    let refused = p.room.made();
    if refused != 0 {
        tracing::info!(refused, "frame generation: there is video memory for our pictures again");
    }
    if amd_path && p.feature.as_ref().is_none_or(|f| f.made_for != wanted) {
        p.pause_fsr_proxy();
    }
    // (Under AMD's swap chain a new scene rectangle in its back buffer starts anew too, larp-amd
    // a4d98c24.)
    let proxy_rect_changed = amd_path && p.proxy_rect != Some(rect);
    let reset = p.anew
        || inputs.reset
        || p.earlier.is_none()
        || proxy_rect_changed
        || amd_path && p.feature.as_ref().is_none_or(|f| f.made_for != wanted);
    // FAVELA (13/12, `LARP_FG_BARS=1`): the picture inside the title's cinema
    // bars, for DLSS-G alone (FSR's generator takes no subrect); a change
    // starts its history anew.
    let subrects = generator == Generator::Dlss && crate::bars::on();
    let bars = if subrects { crate::bars::for_ngx([size[0], size[1]], inputs.render, inputs.vectors_size) } else { None };
    let reset = reset || (subrects && ngx_bars_changed(bars.as_ref(), [size[0], size[1]]));
    let earlier = p.earlier.unwrap_or(view);
    let mut feature = p.feature.clone().filter(|f| f.made_for == wanted);
    let mut made = None;
    // Why the generation failed, if it did.
    let mut failure: Option<String> = None;
    let swap_chain = p.swap_chain.as_raw();
    let frame_ms = p.step.as_secs_f32() * 1000.0;
    // The colour without the interface is only wanted where the interface is no
    // plane of the present ([`crate::hudless`]).
    let hudless = if over.is_empty() { hudless } else { None };
    // FAVELA (13/12): DLSS's evaluations on frame generation's own queue
    // (`LARP_FG_COMPUTE`, [`fg_compute`]).
    if plan_for(fg_compute_live(), generator) == Plan::PreludeAndCompute {
        let frame = OnCompute { wanted, pictures, inputs, view, earlier, reset, feature, each, hudless, now, bars, subrects, size: [size[0], size[1]] };
        let generated = generate_on_compute(p, host, shown, over, frame);
        drop(presenting);
        pacertimer::wake();
        WAITING.notify_one();
        return generated;
    }
    if generator == Generator::Dlss && fg_compute() != FgCompute::Off {
        // On the graphics queue after it fell back.
        COMPUTE_FELL_BACK.fetch_add(1, Relaxed);
    }
    let ran = p.run(host, |list| {
        if feature.is_none() {
            made = Some(make_feature(list, wanted).map(Arc::new));
            feature = made.clone().flatten();
        }
        // SAFETY: an open list of ours; the title's textures, read where
        // the layouts they have hold a copy's read or bracketed to where
        // one does (`crate::barriers::bracket`); our pictures and copies in
        // their states of rest, which they are left in.
        unsafe {
            let (mut read, mut unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_COPY_SOURCE);
            for plane in over {
                let (there, from) = crate::barriers::bracket(plane.0, crate::barriers::ACCESS_COPY_SOURCE);
                read.extend(there);
                unread.extend(from);
            }
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&pictures.kept, PICTURE_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
            list.CopyResource(&pictures.kept, &shown.texture);
            for ((ours, _), plane) in pictures.over.iter().zip(over) {
                list.ResourceBarrier(&[transition(ours, OVER_REST, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(ours, &plane.0.texture);
                list.ResourceBarrier(&[transition(ours, D3D12_RESOURCE_STATE_COPY_DEST, OVER_REST)]);
            }
            // FAVELA (13/12): DLSS-G writes the picture alone: the bars of the
            // frames it generates are the title's.
            if let Some(crop) = &bars
                && feature.as_ref().is_some_and(|f| matches!(f.of, Of::Ngx(_)))
            {
                let used = pictures.generated.len().min(each as usize);
                copy_bars(list, &shown.texture, &pictures.generated[..used], crop.back, [size[0], size[1]]);
            }
            crate::barriers::record_textures(list, &unread);
            // A/B: keep the exact transition order around the evaluation.
            // Reuse the same allocation for the return transitions.
            static BATCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            let batch = *BATCH.get_or_init(|| larp_core::switch::on("LARP_FG_BATCH_TRANSITIONS"));
            let mut barriers = Vec::with_capacity(pictures.generated.len() + 2);
            barriers.push(transition(&pictures.kept, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
            if !batch || feature.is_none() {
                list.ResourceBarrier(&barriers);
                barriers.clear();
            }
            if let Some(feature) = &feature {
                barriers.extend(pictures.generated.iter().map(|g| transition(g, PICTURE_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)));
                if !batch {
                    list.ResourceBarrier(&barriers);
                    barriers.clear();
                }
                if amd_path {
                    // Under AMD's swap chain the generation reads our copy at Present
                    // ([`Pictures::proxy_hudless`]), not the title's ring texture.
                    if let (Some(source), Some(copy)) = (&hudless, &pictures.proxy_hudless) {
                        list.ResourceBarrier(&[
                            transition(&source.texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE),
                            transition(copy, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
                        ]);
                        list.CopyResource(copy, &source.texture);
                        list.ResourceBarrier(&[
                            transition(&source.texture, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST),
                            transition(copy, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                        ]);
                    }
                } else if let Some(hudless) = &hudless {
                    barriers.push(transition(&hudless.texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE));
                }
                if !barriers.is_empty() {
                    list.ResourceBarrier(&barriers);
                    barriers.clear();
                }
                match &feature.of {
                    Of::Ngx(ngx) => {
                        let evaluation = Evaluation {
                            feature: ngx,
                            pictures: &pictures,
                            inputs: &inputs,
                            view: &view,
                            clip_to_earlier: single(&view.clip_to_clip_of(&earlier)),
                            earlier_to_clip: single(&earlier.clip_to_clip_of(&view)),
                            reset,
                            count: each,
                            hudless: hudless.as_ref().map(|h| &h.texture),
                            bars: bars.as_ref(),
                            subrects,
                        };
                        let _evaluating = Timed::of(Span::Evaluate);
                        for index in 1..=each {
                            let result = evaluate(list, &evaluation, index);
                            if !succeeded(result) {
                                failure = Some(format!("an evaluation returned {result:#x}"));
                                break;
                            }
                        }
                    }
                    Of::Fsr(context) => {
                        let [right, up, forward, position] = view.axes();
                        let frame = crate::fsrfg::Frame {
                            swap_chain,
                            depth: &inputs.copies.depth,
                            vectors: &inputs.copies.vectors,
                            picture: &pictures.kept,
                            output: pictures.generated.first(),
                            rect,
                            format,
                            render: inputs.render,
                            // As DLSS-G's: no NaN or infinity reaches FSR's generator.
                            jitter: crate::dlss::sanitize_jitter(inputs.jitter),
                            vectors_scale: crate::dlss::sanitize_mv_scale(inputs.vectors_scale),
                            planes: inputs.planes,
                            fov: inputs.fov,
                            frame_ms,
                            reset,
                            position,
                            up,
                            right,
                            forward,
                            hudless: if amd_path {
                                hudless.as_ref().and(pictures.proxy_hudless.as_ref())
                            } else {
                                hudless.as_ref().map(|h| &h.texture)
                            },
                        };
                        failure = context.generate(list, &frame).err();
                    }
                }
                barriers.extend(pictures.generated.iter().map(|g| transition(g, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PICTURE_REST)));
                if !batch {
                    list.ResourceBarrier(&barriers);
                    barriers.clear();
                }
                if !amd_path && let Some(hudless) = &hudless {
                    barriers.push(transition(&hudless.texture, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, D3D12_RESOURCE_STATE_COPY_DEST));
                    if !batch {
                        list.ResourceBarrier(&barriers);
                        barriers.clear();
                    }
                }
            }
            barriers.push(transition(&pictures.kept, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE, PICTURE_REST));
            list.ResourceBarrier(&barriers);
        }
    });
    // What the list names, until it has run. The colour without the
    // interface goes with its lease on the ring's texture (port of
    // larpcity/larp#4335, naitangs, GPL-3.0): not written again before.
    p.retire(Box::new((pictures.clone(), inputs.copies.clone(), feature.clone(), hudless.clone())));
    match made {
        Some(Some(new)) => {
            if let Some(old) = p.feature.replace(new) {
                p.retire(Box::new(old));
            }
        }
        Some(None) => p.refused = Some(wanted),
        None => {}
    }
    if !ran {
        // Nothing of ours ran: the caller's copy shows the frame.
        give_up(generator, format_args!("a list of ours did not run"));
        return aside(p, failed);
    }
    if feature.is_none() || failure.is_some() {
        if !amd_path {
            failed.fetch_add(1, Relaxed);
        }
        if let Some(why) = failure {
            static SAID: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
            if !SAID[generator.index()].swap(true, Relaxed) {
                tracing::error!(
                    "{} frame generation: {why}; the frame is presented as it is (said once; counted)",
                    generator.name()
                );
            }
            p.failures += 1;
            if p.failures >= FAILURES_TO_GIVE_UP {
                give_up(generator, format_args!("{FAILURES_TO_GIVE_UP} generations failed in a row, the last: {why}"));
            }
        }
        if amd_path {
            // The context goes off the swap chain; the caller presents the frame.
            p.pause_fsr_proxy();
            return aside(p, failed);
        }
        // The title's picture is in ours: shown from there, once.
        p.anew = true;
        p.earlier = None;
        p.show(host, Shown::Kept, Shower::Title);
        return true;
    }
    p.failures = 0;
    p.anew = false;
    p.earlier = Some(view);
    RESETS.fetch_add(u64::from(reset), Relaxed);
    GENERATED[generator.index()].fetch_add(u64::from(each), Relaxed);
    if amd_path {
        // AMD's swap chain generates the frame before this one at the Present below and shows
        // both, paced by its own thread: the title's picture is presented now, the interface
        // drawn by its present callback over every picture it shows.
        let ui = crate::fsrfg::PresentUi {
            planes: pictures.over.clone(),
            panels: proxy_panels,
            size: window,
            format,
            viewport: proxy_viewport,
        };
        let Some(mut job) = p.job(Shown::Kept) else { return aside(p, failed) };
        job.proxy_ui = Some(ui);
        if p.proxy_rect != Some(rect) {
            tracing::info!(
                target: "larp_gpu::host",
                source = ?size,
                back_buffer = ?display_size,
                ?rect,
                "FSR frame generation: AMD's swap chain input geometry (LARP_FSR_FG_PROXY)"
            );
            p.proxy_rect = Some(rect);
        }
        drop(presenting);
        return show_job(host, &job, Shower::Title).is_some();
    }
    // The first generated frame now; the others and the title's own at
    // even steps of its frame time. The steps start when the card has made
    // that picture (`pacer`).
    if pacer_unlocked() {
        // Shown by the pacer, due at once (nothing waits before it: caught up).
        p.waiting.push_back((now, Shown::Generated(0)));
        p.anchor_due = pace_from_made().then_some(now);
    } else if let Some((on, value)) = p.show(host, Shown::Generated(0), Shower::Title) {
        p.anchor = pace_from_made().then_some((on, value, now));
    }
    let step = p.interval / (each + 1);
    for k in 1..each {
        p.waiting.push_back((now + step * k, Shown::Generated(k as usize)));
    }
    p.waiting.push_back((now + step * each, Shown::Kept));
    drop(presenting);
    pacertimer::wake();
    WAITING.notify_one();
    true
}

/// The swap chain's buffers are about to be made again: nothing of ours
/// waits to be shown, and no list of ours that names a buffer still runs.
pub(crate) fn before_resize() {
    let mut presenting = held(&PRESENTING);
    let Some(p) = presenting.as_mut() else { return };
    // FAVELA (`LARP_FG_COMPUTE`): not shown, but ours put back.
    if let Some(host) = crate::host::host() {
        p.drop_first(host);
    }
    DROPPED.fetch_add(p.waiting.len() as u64, Relaxed);
    p.waiting.clear();
    p.anchor = None;
    p.anchor_due = None;
    p.pause_fsr_proxy();
    p.anew = true;
    p.earlier = None;
    p.wait();
}

/// Whether the steps between shown pictures start when the card has made
/// the first generated one (`LARP_FG_PACE_MADE`, on unless `0`) or at the
/// title's present, as before.
fn pace_from_made() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_FG_PACE_MADE").map_or(true, |v| v.trim() != "0"))
}

/// Clamps a measured title frame step before smoothing into `Presenting::interval`.
fn clamp_step(step: Duration) -> Duration {
    step.clamp(Duration::from_millis(4), Duration::from_millis(160))
}

/// Maximum fence-wait / schedule-shift budget for `pacer()`'s anchor.
///
/// `present()` queues `Shown::Kept` at `interval * each / (each + 1)` after the
/// title's present, and `pacer()` adds the anchor shift to every waiting entry.
/// Capping the shift at `interval / (each + 1)` minus a small margin keeps
/// `Kept` strictly ahead of the next title present at 2x to 6x.
fn anchor_wait_cap(interval: Duration, each: u32) -> Duration {
    let slot = interval / (each.max(1) + 1);
    let margin = Duration::from_millis(1).min(slot / 4);
    slot.saturating_sub(margin)
}

/// The thread that shows the pictures that wait, each at its time.
fn pacer() {
    crate::host::frame_thread();
    let Some(host) = crate::host::host() else { return };
    // `LARP_FG_PACER_TIMER=1`: waits on a finer timer, with nothing held.
    let clock = pacertimer::clock();
    let mut presenting = held(&PRESENTING);
    loop {
        spans::woke();
        // FAVELA (`LARP_FG_COMPUTE`): a first generated picture that still
        // waits for the title's submissions is shown before the picture due
        // now ([`pacer_shows_first_now`]); the anchor follows it.
        if let Some(p) = presenting.as_mut()
            && pacer_shows_first_now(p.first.is_some(), p.waiting.front().map(|(at, _)| *at), Instant::now())
        {
            p.show_first(host, Shower::Pacer, FIRST_BY_PACER);
            continue;
        }
        // The first generated picture not yet made: once the card has made
        // it, the pictures that wait move by the time that took, so that
        // each follows the one before by a whole step. Looked at every half
        // millisecond; waited for and shifted by at most `anchor_wait_cap`
        // (`interval / (each + 1) - margin`), so the title's own picture
        // (`Kept`, queued at `interval * each / (each + 1)`) always stays
        // strictly ahead of its next present across 2x to 6x.
        if let Some(p) = presenting.as_mut()
            && let Some((on, value, since)) = p.anchor
        {
            let made = p.own.finished()[on] >= value;
            let took = since.elapsed();
            let each = (p.waiting.len() as u32).max(generated_each()).max(1);
            let most = anchor_wait_cap(p.interval, each);
            if made || took >= most {
                p.anchor = None;
                let shift = took.min(most);
                for (at, _) in p.waiting.iter_mut() {
                    *at += shift;
                }
            } else if let Some(clock) = clock {
                drop(presenting);
                clock.nap(Duration::from_micros(500));
                presenting = held(&PRESENTING);
                continue;
            } else {
                presenting = WAITING
                    .wait_timeout(presenting, Duration::from_micros(500))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                continue;
            }
        }
        let due = presenting.as_ref().and_then(|p| p.waiting.front().map(|(at, _)| *at));
        presenting = match due {
            None => WAITING.wait(presenting).unwrap_or_else(|e| e.into_inner()),
            Some(at) => {
                let now = Instant::now();
                if at > now
                    && let Some(clock) = clock
                {
                    drop(presenting);
                    clock.wait_until(at);
                    held(&PRESENTING)
                } else if at > now {
                    WAITING.wait_timeout(presenting, at - now).unwrap_or_else(|e| e.into_inner()).0
                } else if presenting.as_ref().is_some_and(|p| p.first.is_some()) {
                    // FAVELA (`LARP_FG_COMPUTE`): due only since the look at
                    // the top of the loop (its clock read before this one):
                    // the first generated picture still goes first, there,
                    // never a picture its evaluations wrote or read
                    // (`pacer_shows_first_now`).
                    continue;
                } else {
                    let held_since = Instant::now();
                    let mut job = None;
                    if let Some(p) = presenting.as_mut()
                        && let Some((shown, skipped)) = take_due(&mut p.waiting, now)
                    {
                        if skipped != 0 { DROPPED.fetch_add(skipped, Relaxed); }
                        let _zone = larp_tracy::zone!("frame generation: show a waiting picture");
                        if pacer_unlocked() {
                            // The anchor of a frame whose first generated picture this is.
                            let due = if shown == Shown::Generated(0) { p.anchor_due.take() } else { None };
                            job = p.job(shown).map(|job| (job, due, p.id));
                        } else {
                            p.show(host, shown, Shower::Pacer);
                        }
                    }
                    match job {
                        None => {
                            spans::add(Span::PacerHeld, held_since.elapsed());
                            presenting
                        }
                        Some((job, due, id)) => {
                            // Shown without the presenting side's lock: the
                            // right to show taken before it is let go, so no
                            // present of the title's thread comes between.
                            // (Its list, too, is sent before any generation
                            // of the title's thread overwrites what it reads.)
                            let asked = Instant::now();
                            let showing = held(&SHOWING);
                            let sending = held(&SENDING);
                            spans::step(Shower::Pacer, Step::Wait, asked.elapsed());
                            spans::add(Span::PacerHeld, held_since.elapsed());
                            drop(presenting);
                            let shown = show_held(host, &job, Shower::Pacer, sending);
                            drop(showing);
                            drop(job);
                            let mut again = held(&PRESENTING);
                            // (Still the frame it was shown for: no present of
                            // the title's came between.)
                            if let Some(p) = again.as_mut()
                                && p.id == id
                                && let (Some((on, value)), Some(since)) = (shown, due)
                                && p.last == Some(since)
                            {
                                p.anchor = Some((on, value, since));
                            }
                            again
                        }
                    }
                }
            }
        };
    }
}

/// The report's line (diagnostics builds): what was counted since the last;
/// none for a stretch it was off all through.
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let seconds = held(&LAST).replace(Instant::now()).map_or(0.0, |last| last.elapsed().as_secs_f64());
    if generated_each() == 0 && TITLE_FRAMES.load(Relaxed) == 0 {
        return;
    }
    let take = |v: &AtomicU64| v.swap(0, Relaxed) as f64;
    let per_second = |v: f64| if seconds > 0.0 { v / seconds } else { 0.0 };
    let [dlss, fsr] = [Generator::Dlss, Generator::Fsr].map(|g| g.index());
    let (presented, title) = (take(&PRESENTED), take(&TITLE_FRAMES));
    tracing::debug!(
        "  frame generation {}: per second {:.1} frames generated by DLSS and {:.1} by FSR, {:.1} presented by \
         it, {:.1} of the title's frames; per frame of the title {:.2} input copies, {:.2} presented as they are \
         for no submitted dispatch, {:.2} for no camera, {:.2} read back at once, {:.2} failed with DLSS and \
         {:.2} with FSR (generation, feature or list), {:.2} resets, {:.2} of its own pictures shown late (the \
         next frame was there), {:.2} generated pictures let go; {} inputs of lists never submitted; since the \
         start {} DLSS features and {} FSR contexts made, {} input copy pairs",
        match (running(), generated_each()) {
            (Some(generator), n) if n != 0 => format!("{} {}x", generator.name(), n + 1),
            _ => "off".to_owned(),
        },
        per_second(take(&GENERATED[dlss])),
        per_second(take(&GENERATED[fsr])),
        per_second(presented),
        per_second(title),
        take(&COPIED) / frames,
        take(&NO_INPUTS) / frames,
        take(&NO_CAMERA) / frames,
        take(&STEPPED_ASIDE) / frames,
        take(&FAILED[dlss]) / frames,
        take(&FAILED[fsr]) / frames,
        take(&RESETS) / frames,
        take(&LATE) / frames,
        take(&DROPPED) / frames,
        UNSUBMITTED.swap(0, Relaxed),
        FEATURES[dlss].load(Relaxed),
        FEATURES[fsr].load(Relaxed),
        COPIES_MADE.load(Relaxed),
    );
}

/// FAVELA: whether this card and the models in `LARP_DLSS_PATH` give DLSS and
/// its frame generation, asked as a run asks, without the title.
#[cfg(test)]
#[test]
#[ignore = "requires an NVIDIA card and LARP_DLSS_PATH; no title"]
fn the_card_offers_dlss_and_its_frame_generation() {
    println!("{}", crate::dlss::prepare().expect("DLSS"));
    set_camera_source(|| None);
    for line in prepare() {
        println!("{line}");
    }
    assert!(can(Generator::Dlss));
}

#[cfg(test)]
mod pacing_tests {
    use super::{Duration, anchor_wait_cap, clamp_step};

    // Adapted from VODKA v0.7.1 (0585b408), ilovetoscam's #1143.
    #[test]
    fn abandoned_recording_cannot_clear_or_replay_inputs_after_pointer_reuse() {
        use super::{This, discard_pending, record_pending, submit_pending};
        let ids = [0u32; 2];
        let [a, b]: [This; 2] = ids.each_ref().map(|id| std::ptr::from_ref(id).cast());
        for stale in [None, Some("discarded")] {
            let mut pending = Vec::new();
            record_pending(&mut pending, a as usize, stale);
            record_pending(&mut pending, b as usize, Some("valid"));
            discard_pending(&mut pending, a as usize);
            let mut seen = Vec::new();
            submit_pending(&mut pending, &[b, a], |input| seen.push(input));
            assert_eq!(seen, [Some("valid")]);
        }
    }

    // Adapted from VODKA v0.7.1 (0585b408), ilovetoscam's #1143.
    #[test]
    fn frame_history_recovers_after_a_missed_copy_with_one_reset() {
        use super::{This, carry_reset, discard_pending, record_pending, submit_pending};
        let ids = [0u32; 2];
        let [a, b]: [This; 2] = ids.each_ref().map(|id| std::ptr::from_ref(id).cast());
        // The bool represents the input's reset flag, without GPU resources.
        let mut pending = Vec::new();
        let record = |p: &mut Vec<(usize, Option<bool>)>, list: This, mut next: Option<bool>| {
            let key = list as usize;
            let prior = p.iter_mut().find(|(k, _)| *k == key).map(|(_, input)| input);
            carry_reset(prior, &mut next, |flag| flag);
            record_pending(p, key, next);
        };
        let present = |p: &mut Vec<(usize, Option<bool>)>, lists: &[This]| {
            let mut submitted: Option<Option<bool>> = None;
            for list in lists {
                submit_pending(p, std::slice::from_ref(list), |mut input| {
                    carry_reset(submitted.as_mut(), &mut input, |flag| flag);
                    submitted = Some(input);
                });
            }
            submitted.flatten()
        };
        for previous in [None, Some(true), Some(false)] {
            for same in [true, false] {
                record(&mut pending, a, previous);
                record(&mut pending, if same { a } else { b }, Some(false));
                assert_eq!(present(&mut pending, &[a, b]), Some(previous.unwrap_or(true)));
                record(&mut pending, b, Some(false));
                assert_eq!(present(&mut pending, &[b]), Some(false));
            }
        }
        record(&mut pending, a, None);
        discard_pending(&mut pending, a as usize);
        record(&mut pending, a, Some(false));
        assert_eq!(present(&mut pending, &[a]), Some(false));
        record(&mut pending, a, Some(true));
        record(&mut pending, b, None);
        assert_eq!(present(&mut pending, &[a, b]), None);
    }

    // Adapted from VODKA v0.7.1 (0585b408), ilovetoscam's #1143.
    #[test]
    fn missed_upscale_invalidates_only_the_matching_submission() {
        use super::{This, record_pending, submit_pending};
        let ids = [0u32; 3];
        let [a, b, unrelated]: [This; 3] = ids.each_ref().map(|id| std::ptr::from_ref(id).cast());
        let mut pending = Vec::new();
        let mut submitted = Some("previous");
        record_pending(&mut pending, a as usize, Some("stale"));
        record_pending(&mut pending, b as usize, Some("other"));
        record_pending(&mut pending, a as usize, None);
        submit_pending(&mut pending, &[unrelated], |input| submitted = input);
        assert_eq!(submitted, Some("previous"));
        submit_pending(&mut pending, &[b], |input| submitted = input);
        assert_eq!(submitted, Some("other"));
        submit_pending(&mut pending, &[a], |input| submitted = input);
        assert_eq!(submitted, None);
        assert!(pending.is_empty());
        // A later success on the same list supersedes a miss. Submission order wins.
        record_pending(&mut pending, a as usize, None);
        record_pending(&mut pending, a as usize, Some("recovered"));
        record_pending(&mut pending, b as usize, None);
        let mut events = Vec::new();
        submit_pending(&mut pending, &[b, a, b], |input| events.push(input));
        assert_eq!(events, [None, Some("recovered")]);
        assert!(pending.is_empty());
    }

    #[test]
    fn clamp_step_bounds_low_fps_and_spikes() {
        assert_eq!(clamp_step(Duration::from_millis(1)), Duration::from_millis(4));
        assert_eq!(clamp_step(Duration::from_micros(33_333)), Duration::from_micros(33_333));
        assert_eq!(clamp_step(Duration::from_micros(66_667)), Duration::from_micros(66_667));
        assert_eq!(clamp_step(Duration::from_millis(120)), Duration::from_millis(120));
        assert_eq!(clamp_step(Duration::from_millis(250)), Duration::from_millis(160));
    }

    #[test]
    fn anchor_wait_cap_keeps_kept_before_next_present() {
        // 15 FPS (~66.7 ms), 30 FPS (~33.3 ms), 60 FPS (~16.7 ms), and clamped 160 ms.
        for interval in [
            Duration::from_micros(16_667),
            Duration::from_micros(33_333),
            Duration::from_micros(66_667),
            Duration::from_millis(160),
        ] {
            // (2x to 6x: RTX 50's multi frame generation gives up to 5)
            for each in 1..=super::MOST_GENERATED {
                let step = interval / (each + 1);
                let cap = anchor_wait_cap(interval, each);
                let kept_at = step * each + cap;
                assert!(
                    kept_at < interval,
                    "each={each} interval={interval:?}: kept_at={kept_at:?} must stay < interval"
                );
                assert!(cap > Duration::ZERO, "each={each} interval={interval:?}: cap must be positive");
            }
        }
        // Verify concrete 2x caps at 15 FPS and 30 FPS (slot - 1 ms margin).
        assert_eq!(anchor_wait_cap(Duration::from_millis(66), 1), Duration::from_millis(32));
        assert_eq!(anchor_wait_cap(Duration::from_millis(34), 1), Duration::from_millis(16));
        // At 4x (each=3), cap stays below 1/4 interval so 4x never overflows the next present.
        assert_eq!(anchor_wait_cap(Duration::from_millis(64), 3), Duration::from_millis(15));
        // At 6x (each=5), below 1/6 of the interval; and at the shortest step taken (4 ms).
        assert_eq!(anchor_wait_cap(Duration::from_millis(60), 5), Duration::from_millis(9));
        let shortest = clamp_step(Duration::ZERO);
        for each in 1..=super::MOST_GENERATED {
            let cap = anchor_wait_cap(shortest, each);
            assert!(shortest / (each + 1) * each + cap < shortest && cap > Duration::ZERO, "each={each}");
        }
    }
}

/// FAVELA: 5x and 6x (RTX 50): the counts asked for, the dynamic ones apart
/// from them, and the card's most.
#[cfg(test)]
mod count_tests {
    use super::{DYNAMIC, DYNAMIC_NVIDIA, MOST_GENERATED, card_most, is_dynamic, kept, within_most};

    #[test]
    fn a_dynamic_count_is_never_a_count() {
        assert_eq!(MOST_GENERATED, 5, "6x at most");
        for n in 0..=MOST_GENERATED {
            assert!(!is_dynamic(n), "{n} is a count");
            assert_ne!(n, DYNAMIC);
            assert_ne!(n, DYNAMIC_NVIDIA);
        }
        assert_ne!(DYNAMIC, DYNAMIC_NVIDIA);
        assert!(is_dynamic(DYNAMIC) && is_dynamic(DYNAMIC_NVIDIA));
    }

    #[test]
    fn counts_up_to_five_are_kept_as_they_are() {
        // off, 2x, 3x, 4x, 5x, 6x
        for n in 0..=5 {
            assert_eq!(kept(n), n);
        }
        // (the numbers that were the dynamic ones before 5x and 6x are counts now)
        assert_eq!(kept(4), 4);
        assert_eq!(kept(5), 5);
        assert_eq!(kept(DYNAMIC), DYNAMIC);
        assert_eq!(kept(DYNAMIC_NVIDIA), DYNAMIC_NVIDIA);
        // Any other number: the most.
        assert_eq!(kept(6), 5);
        assert_eq!(kept(99), 5);
        assert_eq!(kept(102), 5);
        assert_eq!(kept(u32::MAX), 5);
    }

    #[test]
    fn the_cards_most_is_what_it_says_within_6x() {
        assert_eq!(card_most(Some(3)), 3, "a 4x card (an older driver or model)");
        assert_eq!(card_most(Some(5)), 5, "a 6x card (RTX 50)");
        assert_eq!(card_most(Some(1)), 1, "a 2x card");
        assert_eq!(card_most(Some(0)), 1);
        assert_eq!(card_most(None), 1, "not said: one");
        assert_eq!(card_most(Some(7)), 5, "never past 6x");
    }

    #[test]
    fn a_fixed_count_is_held_to_the_cards_most() {
        // A 4x card (most 3): 5x and 6x give 4x; what it gives stays as asked.
        for (asked, given) in [(0, 0), (1, 1), (2, 2), (3, 3), (4, 3), (5, 3)] {
            assert_eq!(within_most(asked, 3, "test"), given, "asked {asked} of a 4x card");
        }
        // A 6x card (most 5): every count as asked.
        for asked in 0..=5 {
            assert_eq!(within_most(asked, 5, "test"), asked, "asked {asked} of a 6x card");
        }
        // FSR (one) and no generator.
        assert_eq!(within_most(5, 1, "test"), 1);
        assert_eq!(within_most(5, 0, "test"), 0);
    }
}

// FAVELA: frame generation through NVIDIA Streamline (`crate::slfg`), only with
// `frame_generation_backend = streamline` (or `LARP_FG_BACKEND=streamline`).
// `ForStreamline`, `StreamlineCamera`, `StreamlineCameraConstants`, `StreamlineProjection`,
// `for_streamline` and their tests: ported from larpcity/larp 791bc32a27
// (crates/larp-gpu/src/dlssfg.rs, #3838; GPL-3.0-or-later), which ported them from Darner
// (darner-gpu::streamline, GPL-3.0-or-later). `asked_any`, `sl_want`, `sl_follow` and
// `nvidia_dynamic_is_ours` are ours.

/// Whether frame generation is asked for at all (for `crate::reflex`:
/// Streamline's needs Reflex on).
pub(crate) fn asked_any() -> bool {
    asked() != 0
}

/// FAVELA: what frame generation through Streamline is asked to do at a
/// present, from what [`ask`] and [`ask_target`] were given.
pub(crate) fn sl_want() -> crate::slfg::Want {
    use crate::slfg::Want;
    match asked() {
        0 => Want::Off,
        DYNAMIC => Want::DynamicOurs,
        DYNAMIC_NVIDIA => Want::DynamicNvidia { target_fps: nvidia_target(ASKED_TARGET.load(Relaxed), monitor_hz()) },
        n => Want::Fixed(n.min(MOST_GENERATED)),
    }
}

/// FAVELA: a fixed count asked of Streamline's DLSS-G past what the card
/// gives (`numFramesToGenerateMax`): said once, as on our own path.
pub(crate) fn sl_within_most(want: crate::slfg::Want, most: u32) {
    if let crate::slfg::Want::Fixed(n) = want
        && most != 0
    {
        within_most(n, most, "DLSS-G through Streamline");
    }
}

/// FAVELA: whether NVIDIA's own dynamic is asked for (`crate::slfg`'s
/// check of the driver, before the device is made).
pub(crate) fn nvidia_dynamic_asked() -> bool {
    asked() == DYNAMIC_NVIDIA
}

/// FAVELA: eDynamic's `dynamicTargetFrameRate` for a target asked of `fps`
/// (0 the monitor's) on a monitor of `hz`: held to the monitor's refresh as
/// ours is ([`follow_with`]); 0, which DLSS-G takes as the monitor's, where
/// the target is past it or the monitor's is asked.
fn nvidia_target(fps: u32, hz: Option<f64>) -> u32 {
    if fps == 0 || dynamic::held_to_monitor(fps, hz) { 0 } else { dynamic::target(fps, hz).round() as u32 }
}

/// FAVELA: our dynamic frame generation's count for Streamline's, which
/// gives at most `most` frames to each of the title's: the measure goes on at
/// each of the title's presents ([`follow`]), as on our own path. Where
/// NVIDIA's own (eDynamic) is asked for and not there, and where ours is.
pub(crate) fn sl_follow(most: u32) -> u32 {
    let most = most.clamp(1, MOST_GENERATED);
    follow_with(most, "DLSS-G through Streamline");
    DYNAMIC_COUNT.load(Relaxed).clamp(1, most)
}

/// FAVELA: [`DYNAMIC_NVIDIA`] asked for while the title's frames are
/// presented on our own path (no Streamline in this run): ours runs in its
/// place. Said once.
fn nvidia_dynamic_is_ours() {
    static SAID: Once = Once::new();
    SAID.call_once(|| {
        tracing::info!(
            "frame generation: NVIDIA's Dynamic Multi Frame Generation (frame_generation = dynamic_nvidia) is \
             reached only through Streamline, and Streamline is not in this run ({}); our own dynamic frame \
             generation runs on larp's NGX path in its place",
            crate::slfg::why_not_line()
        );
    });
}

/// A frame's inputs for Streamline's frame generation: the copies of its
/// depth and motion vectors and what its constants are made of.
pub(crate) struct ForStreamline {
    pub depth: ID3D12Resource,
    pub vectors: ID3D12Resource,
    pub render: [u32; 2],
    pub vectors_size: [u32; 2],
    projection: StreamlineProjection,
    /// The title's camera of the frame and of the frame before it, when the
    /// viewport record is the camera of the dispatch (#3838).
    camera: Option<StreamlineCamera>,
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    reset: bool,
    depth_inverted: bool,
    vectors_jittered: bool,
    /// FAVELA: the title's camera was not read for this frame (its record
    /// failed `View::of`, or its constants were not all finite), and
    /// `LARP_SLFG_NO_CAMERA` did not ask for none: the constants are the
    /// dispatch's projection and identities.
    camera_missing: bool,
    /// Held until a later present (the copies the tags name).
    pub keep: Box<dyn std::any::Any + Send>,
}

/// The title's camera of a frame given to Streamline, and of the frame given
/// before it (`None`: none was, or that one had no camera).
#[derive(Clone, Copy)]
struct StreamlineCamera {
    view: View,
    earlier: Option<View>,
}

/// The camera of the last frame given to Streamline: `None` when the present
/// before had no usable frame, `Some(None)` when its frame had no camera.
static SL_EARLIER: Mutex<Option<Option<View>>> = Mutex::new(None);

/// With [`commit_on_present`]: the camera of the frame given for the present
/// under way, [`SL_EARLIER`]'s once that present has shown it.
static SL_CANDIDATE: Mutex<Option<Option<View>>> = Mutex::new(None);

/// `LARP_SL_HISTORY_COMMIT=1` (FAVELA, port of larp-more-better v0.8.1 82a3657a, GPL-3.0; off
/// unless set): the frame before, for DLSS-G's reprojection, is the last one a present showed
/// with generation on, not the last one tagged. After a present that failed, or a frame whose
/// tags or options were refused, the next frame starts anew instead of being reprojected from
/// a picture nobody saw; and a frame that starts anew has identity transforms.
fn commit_on_present() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SL_HISTORY_COMMIT");
        if on {
            tracing::info!(
                target: "larp_gpu::host",
                "Streamline: the frame before is the last one shown, not the last one tagged (LARP_SL_HISTORY_COMMIT)"
            );
        }
        on
    })
}

/// Takes the camera of the frame before out of `earlier`, and notes `now` as the present's own
/// in `candidate`: until [`settle`] there is no frame before.
fn begin(earlier: &Mutex<Option<Option<View>>>, candidate: &Mutex<Option<Option<View>>>, now: Option<View>) -> Option<Option<View>> {
    *held(candidate) = Some(now);
    held(earlier).take()
}

/// The present [`begin`] was for is over: the frame it had is the frame before where it was `shown`.
fn settle(earlier: &Mutex<Option<Option<View>>>, candidate: &Mutex<Option<Option<View>>>, shown: bool) {
    let now = held(candidate).take();
    if shown && now.is_some() {
        *held(earlier) = now;
    }
}

/// A present through Streamline is over; `shown`: it succeeded, with the frame's tags taken and
/// generation on (`crate::slfg::settled`). Nothing without [`commit_on_present`].
pub(crate) fn streamline_presented(shown: bool) {
    if commit_on_present() {
        settle(&SL_EARLIER, &SL_CANDIDATE, shown);
    }
}

/// `LARP_SLFG_NO_CAMERA=1`: Streamline's frame generation is given identity
/// clip-to-clip transforms and a camera at the origin, as from #590 to
/// v1.3.0-rc.1, whatever the title's camera is.
fn streamline_without_camera() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_SLFG_NO_CAMERA");
        if on {
            tracing::info!("Streamline: the title's camera is not given to frame generation (LARP_SLFG_NO_CAMERA)");
        }
        on
    })
}

/// The camera to give Streamline for a frame whose view is `now`, after a
/// frame whose camera was `previous` (see [`SL_EARLIER`]); and whether the
/// history must start anew: the first frame, or a change between the title's
/// camera and none.
fn streamline_camera(previous: Option<Option<View>>, now: Option<View>) -> (Option<StreamlineCamera>, bool) {
    let anew = previous.map(|earlier| earlier.map(|v| v.card)) != Some(now.map(|v| v.card));
    // (The title's camera and the card's are not of one line: no way between them.)
    let earlier = previous.flatten().filter(|v| now.is_some_and(|n| n.card == v.card));
    (now.map(|view| StreamlineCamera { view, earlier }), anew)
}

/// The camera part of Streamline's constants: the projection and its
/// inverse, the two clip-to-clip transforms, the camera in the world, and
/// near, far, field of view and aspect.
struct StreamlineCameraConstants {
    to_clip: [[f32; 4]; 4],
    from_clip: [[f32; 4]; 4],
    clip_to_prev_clip: [[f32; 4]; 4],
    prev_clip_to_clip: [[f32; 4]; 4],
    /// Right, up, forward and position.
    axes: [[f32; 3]; 4],
    near: f32,
    far: f32,
    fov: f32,
    aspect: f32,
}

const IDENTITY: [[f32; 4]; 4] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]];

impl StreamlineCameraConstants {
    /// With the title's camera: its projection and place in the world, and
    /// the transforms between its clip space and the earlier frame's, as
    /// larp's own DLSS frame generation gives NGX (`evaluate`). The title's
    /// vectors include the camera's motion; DLSS-G still reprojects depth
    /// with these, and with identities here every moving camera made what
    /// stands still on screen (a driven car) flicker (#3838). Without a
    /// camera, or without an earlier one: the dispatch's projection and
    /// identities.
    fn of(camera: Option<&StreamlineCamera>, projection: &StreamlineProjection) -> Self {
        let fallback = Self {
            to_clip: projection.to_clip,
            from_clip: projection.from_clip,
            clip_to_prev_clip: IDENTITY,
            prev_clip_to_clip: IDENTITY,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]],
            near: projection.near,
            far: projection.far,
            fov: projection.fov,
            aspect: projection.aspect,
        };
        camera.and_then(Self::title).unwrap_or(fallback)
    }

    /// FAVELA: the constants of the title's `camera`, where every value of
    /// them is finite; else `None` ([`Self::of`] then gives identities, and
    /// the frame counts as one without the camera, `ForStreamline::camera_missing`).
    fn title(camera: &StreamlineCamera) -> Option<Self> {
        let view = &camera.view;
        let earlier = camera.earlier.as_ref().unwrap_or(view);
        let with_camera = Self {
            to_clip: single(&view.to_clip),
            from_clip: single(&view.from_clip),
            clip_to_prev_clip: single(&view.clip_to_clip_of(earlier)),
            prev_clip_to_clip: single(&earlier.clip_to_clip_of(view)),
            axes: view.axes(),
            near: view.near,
            far: view.far,
            fov: view.fov,
            aspect: view.aspect,
        };
        let finite = [with_camera.to_clip, with_camera.from_clip, with_camera.clip_to_prev_clip, with_camera.prev_clip_to_clip]
            .iter()
            .flatten()
            .flatten()
            .chain(with_camera.axes.iter().flatten())
            .all(|v| v.is_finite());
        finite.then_some(with_camera)
    }
}

struct StreamlineProjection {
    to_clip: [[f32; 4]; 4],
    from_clip: [[f32; 4]; 4],
    near: f32,
    far: f32,
    fov: f32,
    aspect: f32,
}

impl StreamlineProjection {
    fn new(planes: [f32; 2], fov: f32, render: [u32; 2], depth_inverted: bool) -> Option<Self> {
        const FAR_LIMIT: f32 = 1e30;
        // The title can list the two planes in reverse order. Keep the
        // far-plane constant finite when the projection extends to infinity.
        let near = planes[0].min(planes[1]);
        let far = planes[0].max(planes[1]);
        if planes.iter().any(|plane| plane.is_nan())
            || !(0.0 < near && near < far.min(FAR_LIMIT) && 0.01 < fov && fov < 3.1)
            || render.contains(&0)
        {
            return None;
        }
        // Left-handed perspective in Streamline's row-vector layout.
        // Keep intermediate calculations in f64 for close or large planes.
        let aspect = f64::from(render[0]) / f64::from(render[1]);
        let y = 1.0 / (f64::from(fov) * 0.5).tan();
        let x = y / aspect;
        let (n, f) = (f64::from(near), f64::from(far));
        let (a, b) = match (far >= FAR_LIMIT, depth_inverted) {
            (false, false) => (f / (f - n), -n * f / (f - n)),
            (false, true) => (-n / (f - n), n * f / (f - n)),
            (true, false) => (1.0, -n),
            (true, true) => (0.0, n),
        };
        let to_clip = single(&[[x, 0.0, 0.0, 0.0], [0.0, y, 0.0, 0.0], [0.0, 0.0, a, 1.0], [0.0, 0.0, b, 0.0]]);
        let from_clip = single(&[[1.0 / x, 0.0, 0.0, 0.0], [0.0, 1.0 / y, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0 / b], [0.0, 0.0, 1.0, -a / b]]);
        if !to_clip.iter().chain(&from_clip).flatten().all(|v| v.is_finite()) {
            return None;
        }
        Some(Self { to_clip, from_clip, near, far: far.min(FAR_LIMIT), fov, aspect: aspect as f32 })
    }
}

#[cfg(test)]
#[test]
fn streamline_projection_maps_depth_and_inverts_clip_space() {
    let near = 0.2;
    for far in [900.0, f32::INFINITY, f32::MAX] {
        for inverted in [false, true] {
            let planes = if inverted { [far, near] } else { [near, far] };
            let projection = StreamlineProjection::new(planes, 1.0, [2560, 1080], inverted).unwrap();
            let m = projection.to_clip;
            let depth = |z: f32| m[2][2] + m[3][2] / z;
            let near_depth = if inverted { 1.0 } else { 0.0 };
            assert!((depth(near) - near_depth).abs() < 1e-6);
            assert!((depth(far) - (1.0 - near_depth)).abs() < 1e-6);
            assert!((m[1][1] / m[0][0] - 2560.0 / 1080.0).abs() < 1e-6);
            assert!(projection.far.is_finite());

            let to_double = |m: [[f32; 4]; 4]| m.map(|row| row.map(f64::from));
            let round_trip = mul(&to_double(m), &to_double(projection.from_clip));
            for (i, row) in round_trip.iter().enumerate() {
                for (j, value) in row.iter().enumerate() {
                    assert!((value - f64::from(i == j)).abs() < 1e-6);
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn streamline_projection_rejects_invalid_inputs() {
    for planes in [[f32::NAN, 20.0], [1.0, f32::NAN], [1.0, 1.0], [0.0, 20.0], [f32::INFINITY; 2]] {
        assert!(StreamlineProjection::new(planes, 1.0, [1280, 720], true).is_none());
    }
    assert!(StreamlineProjection::new([1.0, 20.0], f32::INFINITY, [1280, 720], true).is_none());
    assert!(StreamlineProjection::new([1.0, 20.0], 1.0, [0, 720], true).is_none());
}

/// The inputs of the frame last submitted, taken (each frame's once), for
/// Streamline's frame generation. Consume the frame even with generation off.
pub(crate) fn for_streamline(enabled: bool) -> Option<ForStreamline> {
    let frame = streamline_frame(enabled);
    if frame.is_none() {
        // No frame given: the next one has no earlier camera.
        *held(&SL_EARLIER) = None;
        *held(&SL_CANDIDATE) = None;
    }
    frame
}

fn streamline_frame(enabled: bool) -> Option<ForStreamline> {
    let inputs = take_submitted()?;
    if !enabled {
        return None;
    }
    for (size, (width, height, _)) in [inputs.render, inputs.vectors_size].into_iter().zip(inputs.copies.made_for) {
        if size.contains(&0) || u64::from(size[0]) > width || size[1] > height {
            return None;
        }
    }
    if !inputs.jitter.iter().chain(&inputs.vectors_scale).all(|v| v.is_finite()) {
        return None;
    }
    let Some(projection) = StreamlineProjection::new(inputs.planes, inputs.fov, inputs.render, inputs.depth_inverted) else {
        NO_CAMERA.fetch_add(1, Relaxed);
        return None;
    };
    let without = streamline_without_camera();
    let card = || inputs.card_camera.as_ref().and_then(|c| View::of(c, &inputs)).map(|v| View { card: true, ..v });
    let title = || inputs.camera.as_ref().and_then(|camera| View::of(camera, &inputs));
    let view = if without { None } else { card().or_else(title) };
    let previous = if commit_on_present() { begin(&SL_EARLIER, &SL_CANDIDATE, view) } else { held(&SL_EARLIER).replace(view) };
    let (camera, anew) = streamline_camera(previous, view);
    // FAVELA: where `StreamlineCameraConstants::of` gives identities (no
    // camera read, or its constants not all finite).
    let camera_missing = !without && camera.as_ref().and_then(StreamlineCameraConstants::title).is_none();
    TITLE_FRAMES.fetch_add(1, Relaxed);
    Some(ForStreamline {
        depth: inputs.copies.depth.clone(),
        vectors: inputs.copies.vectors.clone(),
        render: inputs.render,
        vectors_size: inputs.vectors_size,
        projection,
        camera,
        jitter: inputs.jitter,
        vectors_scale: inputs.vectors_scale,
        reset: inputs.reset || anew,
        depth_inverted: inputs.depth_inverted,
        vectors_jittered: inputs.vectors_jittered,
        camera_missing,
        keep: Box::new(inputs.copies.clone()),
    })
}

/// FAVELA (14/12): a frame's constants as XeSS-FG takes them
/// (`xefg_swapchain_frame_constant_data_t`): the view and projection
/// matrices in the title's row-vector layout (translation in the fourth row),
/// the jitter and motion vector scale in pixels, and the kinds of its depth
/// and vectors.
pub(crate) struct ForXefg {
    pub view: [[f32; 4]; 4],
    pub projection: [[f32; 4]; 4],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub reset: bool,
    pub depth_inverted: bool,
    pub vectors_jittered: bool,
}

impl ForStreamline {
    /// FAVELA (14/12): XeSS-FG's constants of the frame ([`ForXefg`]): with
    /// the title's camera its world-to-camera matrix and its projection,
    /// without it identity and the dispatch's projection; a zero or a value
    /// that is not finite in the motion vector scale is 1.
    pub(crate) fn for_xefg(&self) -> ForXefg {
        let title = self.camera.as_ref().filter(|_| !self.camera_missing).map(|c| c.view);
        let (view, projection) = match title {
            Some(v) => (single(&v.from_world), single(&v.to_clip)),
            None => (IDENTITY, self.projection.to_clip),
        };
        ForXefg {
            view,
            projection,
            jitter: crate::dlss::sanitize_jitter(self.jitter),
            vectors_scale: crate::dlss::sanitize_mv_scale(self.vectors_scale),
            reset: self.reset,
            depth_inverted: self.depth_inverted,
            vectors_jittered: self.vectors_jittered,
        }
    }

    /// Whether the frame's constants are of the title's camera (else of the
    /// dispatch's projection alone, with identity clip-to-clip transforms).
    pub(crate) fn has_camera(&self) -> bool {
        self.camera.is_some()
    }

    /// FAVELA: the title's camera was asked for and not read for this frame
    /// (not `LARP_SLFG_NO_CAMERA`): DLSS-G would get identities.
    pub(crate) fn camera_missing(&self) -> bool {
        self.camera_missing
    }

    /// Streamline's common constants of the frame. The title's vectors
    /// include the camera's motion (`camera_motion_included`); the camera
    /// itself is the title's when there is one ([`StreamlineCameraConstants::of`]).
    pub(crate) fn constants(&self, reset_history: bool) -> crate::slfg::abi::Constants {
        use crate::slfg::abi;
        let scale = |v: f32| if v == 0.0 { 1.0 } else { v };
        let mut from = self.camera;
        if commit_on_present() && (self.reset || reset_history) {
            // (a frame that starts anew is reprojected from none)
            from = from.map(|c| StreamlineCamera { earlier: None, ..c });
        }
        let camera = StreamlineCameraConstants::of(from.as_ref(), &self.projection);
        let [right, up, forward, at] = camera.axes;
        abi::Constants {
            base: abi::BaseStructure::new(abi::CONSTANTS, 2),
            camera_view_to_clip: camera.to_clip,
            clip_to_camera_view: camera.from_clip,
            clip_to_lens_clip: IDENTITY,
            clip_to_prev_clip: camera.clip_to_prev_clip,
            prev_clip_to_clip: camera.prev_clip_to_clip,
            jitter_offset: self.jitter,
            mvec_scale: [0, 1].map(|i| scale(self.vectors_scale[i]) / self.vectors_size[i] as f32),
            camera_pinhole_offset: [0.0, 0.0],
            camera_pos: at,
            camera_up: up,
            camera_right: right,
            camera_fwd: forward,
            camera_near: camera.near,
            camera_far: camera.far,
            camera_fov: camera.fov,
            camera_aspect_ratio: camera.aspect,
            // FAVELA: Streamline's own default (`INVALID_FLOAT`), as vodka
            // went back to in v0.5.2; 0.0 is every vector at rest.
            // `LARP_SL_MVEC_INVALID_ZERO=1`: 0.0 as before (halo test, 12/12).
            motion_vectors_invalid_value: crate::slfg::mvec_invalid_value(),
            depth_inverted: abi::boolean(self.depth_inverted),
            camera_motion_included: abi::TRUE,
            motion_vectors_3d: abi::FALSE,
            reset: abi::boolean(self.reset || reset_history),
            orthographic_projection: abi::FALSE,
            motion_vectors_dilated: abi::FALSE,
            motion_vectors_jittered: abi::boolean(self.vectors_jittered),
            min_relative_linear_depth_object_separation: 40.0,
        }
    }
}

#[cfg(test)]
mod streamline_camera_tests {
    use super::{Camera, IDENTITY, StreamlineCameraConstants, StreamlineProjection, View, streamline_camera};

    const NEAR: f32 = 0.2;
    const FAR: f32 = 900.0;
    const FOV_DEGREES: f32 = 60.0;

    /// A camera at `at`, turned by `yaw` radians about its up axis; the
    /// dispatch's depth inverted (its two planes swapped), as the title's.
    fn view(at: [f32; 3], yaw: f32) -> View {
        let (s, c) = yaw.sin_cos();
        let camera = Camera {
            matrix: [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [at[0], at[1], at[2], 1.0]],
            near: NEAR,
            far: FAR,
            fov_degrees: FOV_DEGREES,
            aspect: 16.0 / 9.0,
        };
        View::of_dispatch(&camera, [FAR, NEAR], FOV_DEGREES.to_radians(), true).expect("a camera")
    }

    fn projection() -> StreamlineProjection {
        StreamlineProjection::new([FAR, NEAR], FOV_DEGREES.to_radians(), [1280, 720], true).unwrap()
    }

    /// A point of the world in a view's clip space, divided.
    fn seen(view: &View, point: [f64; 3]) -> [f64; 3] {
        let p = [point[0], point[1], point[2], 1.0];
        let through = |m: &[[f64; 4]; 4], v: [f64; 4]| [0, 1, 2, 3].map(|j| (0..4).map(|k| v[k] * m[k][j]).sum::<f64>());
        let clip = through(&view.to_clip, through(&view.from_world, p));
        [clip[0] / clip[3], clip[1] / clip[3], clip[2] / clip[3]]
    }

    fn through(m: &[[f32; 4]; 4], v: [f64; 3]) -> [f64; 3] {
        let p = [v[0], v[1], v[2], 1.0];
        let out = [0, 1, 2, 3].map(|j| (0..4).map(|k| p[k] * f64::from(m[k][j])).sum::<f64>());
        [out[0] / out[3], out[1] / out[3], out[2] / out[3]]
    }

    #[test]
    fn a_moving_camera_gives_streamline_the_transform_between_its_two_frames() {
        // #3838: a point at rest in the world, seen by a camera that moved
        // and turned between two frames.
        let (earlier, now) = (view([10.0, 2.0, 5.0], 0.10), view([10.6, 2.0, 4.1], 0.14));
        let (camera, anew) = streamline_camera(Some(Some(earlier)), Some(now));
        assert!(!anew);
        let constants = StreamlineCameraConstants::of(camera.as_ref(), &projection());
        assert_ne!(constants.clip_to_prev_clip, IDENTITY);
        let point = [12.0, 3.0, -20.0];
        let (was, is) = (seen(&earlier, point), seen(&now, point));
        assert!(is[0].abs() < 1.0 && is[1].abs() < 1.0 && (0.0..1.0).contains(&is[2]), "the point is in view: {is:?}");
        assert!((was[0] - is[0]).abs() > 0.01, "the point moved on screen");
        for (got, want) in through(&constants.clip_to_prev_clip, is).into_iter().zip(was) {
            assert!((got - want).abs() < 1e-3, "clip to earlier clip: {got} for {want}");
        }
        for (got, want) in through(&constants.prev_clip_to_clip, was).into_iter().zip(is) {
            assert!((got - want).abs() < 1e-3, "earlier clip to clip: {got} for {want}");
        }
        // The camera in the world, looking down its negative third axis.
        let [right, up, forward, at] = constants.axes;
        assert_eq!(at, [10.6, 2.0, 4.1]);
        assert_eq!(up, [0.0, 1.0, 0.0]);
        assert!((right[0] - 0.14f32.cos()).abs() < 1e-6 && (forward[2] + 0.14f32.cos()).abs() < 1e-6);
        assert_eq!(constants.to_clip[2][3], -1.0);
        assert_eq!((constants.near, constants.far), (NEAR, FAR));
    }

    #[test]
    fn a_camera_at_rest_gives_streamline_identities() {
        let now = view([1.0, 2.0, 3.0], 0.5);
        let (camera, anew) = streamline_camera(Some(Some(now)), Some(now));
        assert!(!anew);
        let constants = StreamlineCameraConstants::of(camera.as_ref(), &projection());
        for (row, identity) in constants.clip_to_prev_clip.iter().zip(IDENTITY) {
            for (got, want) in row.iter().zip(identity) {
                assert!((got - want).abs() < 1e-4, "{:?}", constants.clip_to_prev_clip);
            }
        }
    }

    #[test]
    fn streamline_history_starts_anew_when_the_camera_comes_or_goes() {
        let now = view([0.0, 0.0, 0.0], 0.0);
        // The first frame after none: no earlier camera, identities, anew.
        let (camera, anew) = streamline_camera(None, Some(now));
        assert!(anew && camera.is_some_and(|c| c.earlier.is_none()));
        let constants = StreamlineCameraConstants::of(camera.as_ref(), &projection());
        assert_eq!(constants.clip_to_prev_clip, IDENTITY);
        assert_eq!(constants.prev_clip_to_clip, IDENTITY);
        // The camera comes, and goes.
        let (camera, anew) = streamline_camera(Some(None), Some(now));
        assert!(anew && camera.is_some_and(|c| c.earlier.is_none()));
        let (camera, anew) = streamline_camera(Some(Some(now)), None);
        assert!(anew && camera.is_none());
        // No camera on either frame: as before, nothing anew.
        let (camera, anew) = streamline_camera(Some(None), None);
        assert!(!anew && camera.is_none());
    }

    /// `LARP_SL_HISTORY_COMMIT`: a frame a present did not show is no frame's
    /// earlier one, and nor is the one before it.
    #[test]
    fn only_a_frame_a_present_showed_is_the_frame_before() {
        use super::{begin, settle};
        use std::sync::Mutex;
        let (earlier, candidate) = (Mutex::new(None), Mutex::new(None));
        let at = |x: f32| Some(view([x, 0.0, 0.0], 0.0));
        let place = |v: Option<Option<View>>| v.flatten().map(|v| v.axes()[3][0]);
        assert!(begin(&earlier, &candidate, at(1.0)).is_none(), "the first frame");
        settle(&earlier, &candidate, true);
        assert_eq!(place(begin(&earlier, &candidate, at(2.0))), Some(1.0));
        // Its present fails, or its tags are refused.
        settle(&earlier, &candidate, false);
        let after = begin(&earlier, &candidate, at(3.0));
        assert!(after.is_none());
        assert!(streamline_camera(after, at(3.0)).1, "the history starts anew");
        settle(&earlier, &candidate, true);
        assert_eq!(place(begin(&earlier, &candidate, at(4.0))), Some(3.0));
        // A frame without the camera counts as one, and a present with no frame leaves none.
        settle(&earlier, &candidate, true);
        begin(&earlier, &candidate, None);
        settle(&earlier, &candidate, true);
        assert!(matches!(begin(&earlier, &candidate, None), Some(None)));
        *candidate.lock().unwrap() = None;
        settle(&earlier, &candidate, true);
        assert!(begin(&earlier, &candidate, at(5.0)).is_none());
    }

    /// The resolve's constants for a camera at `at` turned by `yaw`, jittered by `jitter`
    /// pixels at `render`.
    fn card_words(at: [f32; 3], yaw: f32, jitter: [f32; 2], render: [u32; 2]) -> Vec<u32> {
        let (s, c) = yaw.sin_cos();
        let inverse = [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let y = 1.0 / (FOV_DEGREES.to_radians() * 0.5).tan();
        let mut words = vec![0.0f32; 120];
        for (i, row) in inverse.iter().enumerate() {
            for (j, &v) in row.iter().enumerate() {
                words[32 + i * 4 + j] = v;
                words[j * 4 + i] = v;
            }
        }
        (words[16], words[21]) = (y * 9.0 / 16.0, y);
        words[24] = jitter[0] / render[0] as f32 * -2.0;
        words[25] = jitter[1] / render[1] as f32 * 2.0;
        (words[27], words[30]) = (-1.0, NEAR);
        words[48..51].copy_from_slice(&at);
        words.into_iter().map(f32::to_bits).collect()
    }

    /// `LARP_FG_CAMERA=synced`: the camera of the frame the card draws is told by the
    /// dispatch's own jitter, and is the one the title's side would have had for that frame.
    #[test]
    fn the_cards_camera_is_the_one_of_the_dispatchs_jitter() {
        use super::{CardCamera, DispatchLens, camera_apart, card_camera};
        let render = [2224, 1248];
        let lens = |jitter| DispatchLens { render, jitter, planes: [FAR, NEAR], fov: FOV_DEGREES.to_radians() };
        let kept: Vec<_> = [
            CardCamera::of_constants(&card_words([10.0, 2.0, 5.0], 0.10, [0.25, -0.125], render), 7),
            CardCamera::of_constants(&card_words([10.6, 2.0, 4.1], 0.14, [-0.375, 0.25], render), 8),
        ]
        .into_iter()
        .map(|c| c.expect("a camera"))
        .collect();
        let found = card_camera(&kept, 8, &lens([-0.375, 0.25])).expect("the frame's camera");
        let of = View::of_dispatch(&found, [FAR, NEAR], FOV_DEGREES.to_radians(), true).expect("a view");
        let title = view([10.6, 2.0, 4.1], 0.14);
        assert_eq!(of.axes(), title.axes());
        for (a, b) in of.to_clip.iter().flatten().zip(title.to_clip.iter().flatten()) {
            assert!((a - b).abs() < 1e-5, "{a} for {b}");
        }
        // The camera of the frame before is another, and said to be.
        let before = card_camera(&kept, 8, &lens([0.25, -0.125])).expect("one frame before");
        let (turn, way) = camera_apart(&before, &found);
        assert!((turn - 0.04f32.to_degrees()).abs() < 1e-2 && (way - 1.0817).abs() < 1e-3, "{turn} {way}");
        // No jitter of theirs, too old, another shape or lens: none.
        assert!(card_camera(&kept, 8, &lens([0.0, 0.0])).is_none());
        assert!(card_camera(&kept, 20, &lens([-0.375, 0.25])).is_none());
        assert!(card_camera(&kept, 8, &DispatchLens { render: [1248, 1248], ..lens([-0.375, 0.25]) }).is_none());
        assert!(card_camera(&kept, 8, &DispatchLens { fov: 1.2, ..lens([-0.375, 0.25]) }).is_none());
        // Two resolves with one jitter and two cameras prove nothing.
        let mut two = kept.clone();
        two.push(CardCamera::of_constants(&card_words([0.0; 3], 0.9, [-0.375, 0.25], render), 8).unwrap());
        assert!(card_camera(&two, 8, &lens([-0.375, 0.25])).is_none());
        assert!(CardCamera::of_constants(&[0; 120], 1).is_none());
    }

    /// The card's camera and the title's are two lines: a change between them starts anew.
    #[test]
    fn a_change_between_the_cards_camera_and_the_titles_starts_anew() {
        let title = view([1.0, 0.0, 0.0], 0.0);
        let card = View { card: true, ..title };
        let (camera, anew) = streamline_camera(Some(Some(title)), Some(card));
        assert!(anew && camera.is_some_and(|c| c.earlier.is_none()));
        let (camera, anew) = streamline_camera(Some(Some(card)), Some(card));
        assert!(!anew && camera.is_some_and(|c| c.earlier.is_some()));
    }

    #[test]
    fn the_camera_asked_for_is_the_titles_unless_named() {
        use super::{FgCamera, fg_camera_named};
        for word in [None, Some(""), Some("0"), Some("title")] {
            assert_eq!(fg_camera_named(word), Ok(FgCamera::Title));
        }
        assert_eq!(fg_camera_named(Some(" Synced ")), Ok(FgCamera::Synced));
        assert_eq!(fg_camera_named(Some("watch")), Ok(FgCamera::Watch));
        assert!(fg_camera_named(Some("projection")).is_err());
    }

    /// FAVELA: a camera whose constants are not all finite is not the
    /// title's: identities, as without one (counted as missing).
    #[test]
    fn a_camera_not_finite_is_not_the_titles() {
        let now = view([0.0, 0.0, 0.0], 0.0);
        let (camera, _) = streamline_camera(Some(Some(now)), Some(now));
        assert!(camera.as_ref().and_then(StreamlineCameraConstants::title).is_some());
        let mut broken = camera.expect("a camera");
        broken.view.to_clip[0][0] = f64::NAN;
        assert!(StreamlineCameraConstants::title(&broken).is_none());
        assert_eq!(StreamlineCameraConstants::of(Some(&broken), &projection()).clip_to_prev_clip, IDENTITY);
    }

    #[test]
    fn streamline_without_a_camera_gets_the_dispatch_projection_and_identities() {
        let projection = projection();
        let constants = StreamlineCameraConstants::of(None, &projection);
        assert_eq!(constants.clip_to_prev_clip, IDENTITY);
        assert_eq!(constants.prev_clip_to_clip, IDENTITY);
        assert_eq!(constants.to_clip, projection.to_clip);
        assert_eq!(constants.from_clip, projection.from_clip);
        assert_eq!(constants.axes, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]]);
    }
}

/// FAVELA: NVIDIA's eDynamic target is held to the monitor as ours is.
#[cfg(test)]
mod nvidia_target_tests {
    use super::nvidia_target;

    #[test]
    fn a_target_past_the_monitor_is_the_monitors() {
        assert_eq!(nvidia_target(240, Some(165.0)), 0, "past a 165 Hz monitor: its refresh");
        assert_eq!(nvidia_target(120, Some(165.0)), 120);
        assert_eq!(nvidia_target(0, Some(165.0)), 0, "the monitor's, asked");
        assert_eq!(nvidia_target(240, None), 240, "monitor not known: as asked");
    }
}
