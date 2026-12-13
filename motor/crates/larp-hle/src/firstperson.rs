//! The title's own first-person view (`larp_game::hooks::FirstPerson`): the
//! Motor FAVELA option `first_person` (Configurações > Tela > Motor FAVELA in
//! the title's menu, F10 > Mecânicas; `settings.ini` `first_person = off|on`,
//! off by default; `LARP_FIRST_PERSON` wins over the file).
//!
//! Ported from larpcity/larp `crates/larp-hle/src/firstperson.rs` (GPL-3.0),
//! PR #2767 by reqlay, "use native view_state transitions, unlock 1P prompt,
//! fix 1P blink" (merged 12/12/2026 as 55d0a172; first version SheppardX,
//! #86). [`install`] hooks `view_state::Update` (`title+0x42240E0`) right
//! before the native 1P toggle check to drive one-shot transitions through the
//! title's own `SetViewMode` and distance-preset helpers, unlocks and
//! registers the title's native 1P/3P prompt (`0x5596a781`), and suppresses
//! redundant 1P transition blinks queued by camera sub-states while already in
//! first-person view. Head, body, aim and the car's interior are the title's
//! own first-person mode; nothing here draws a camera.
//!
//! FAVELA changes to the port:
//! - Two states: [`set`] is what the menu or the settings file say (the
//!   option), `ON` what is in play this session. With the option off nothing
//!   of it acts: the native prompt is not registered, no blink is suppressed,
//!   the title's prompt is not even asked about, and the view is given back
//!   to third person once if (and only if) we had put it in first person.
//!   Upstream leaves the prompt and the blink suppression active with the
//!   option off (its PR's scope note; the likely path of larp #4504, 1P
//!   forced with the option off). The title's own first-person moments
//!   (phone, inspecting, fishing) are never fought: nothing forces third
//!   person each frame.
//! - The prompt's `CanActivate()` refusal is patched only when the option is
//!   on at the start (title code is not rewritten once it runs): turned on
//!   later in the session, the view goes to first person at once and the
//!   game's own First/Third person prompt comes at the next start.
//! - The native prompt switches the view for the session only: the option
//!   (the menu's row, `settings.ini`) stays as the player set it (no
//!   `take_native_sync`). There is no hotkey (upstream's F7: larp #5166,
//!   players left in first person by a stray F7 written to `settings.ini`;
//!   in FAVELA F7 is the diagnostic capture).
//! - Every place used is compared before anything is written (the three
//!   calls with the instructions that set them up, the patched instruction,
//!   the first instructions of each title function called); one byte off and
//!   nothing is installed, and the log says what differs.
//! - The view-state step runs under `catch_unwind`: nothing unwinds into the
//!   title.

use std::cell::RefCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use larp_game::hooks::{FirstPerson as FirstPersonHooks, ViewStateLayout};
use larp_loader::callhook::{self, Regs};

const THIRD_PERSON: u32 = 0;
const FIRST_PERSON: u32 = 2;
const DEFAULT_TP_DIST: u32 = 2;
const NATIVE_FP_PROMPT_HASH: u32 = 0x5596_A781;
const FP_BLINK_LAYER: u32 = 0x11;
/// The prompt's `CanActivate()` refusal (`mov eax, 198h`) and what it becomes (`mov eax, 1`).
const PROMPT_REFUSAL: [u8; 5] = [0xB8, 0x98, 0x01, 0x00, 0x00];
const PROMPT_ALLOW: [u8; 5] = [0xB8, 0x01, 0x00, 0x00, 0x00];
// Build 1.0.2.1 prompt-manager fired list offsets (`title+0x42242BA`).
const PROMPT_FIRED_COUNT_AT: usize = 0xE94;
const PROMPT_FIRED_LIST_AT: usize = 0xE98;
// Build 1.0.2.1 `camGameplayDirector` and metadata offsets (`title+0x420F3E0`).
const GP_META_AT: usize = 0x270;
const GP_META_FP_BLINK_AT: usize = 0x190;
const GP_FP_ACTIVE_AT: usize = 0xBEC;
const GP_SWITCHED_TO_TP_AT: usize = 0xBF1;
const GP_SWITCHED_TO_FP_AT: usize = 0xBF2;

/// Where the hooks stand.
const NOT_TRIED: u8 = 0;
const INSTALLED: u8 = 1;
const REFUSED: u8 = 2;

struct ViewStateRuntime {
    layout: ViewStateLayout,
    after_stub: usize,
    set_view_mode: usize,
    get_pref_dist: usize,
    apply_dist_mode: usize,
    update_presets: usize,
    register_prompt: usize,
    prompt_fired: usize,
    prompt_mgr: usize,
    dominant_director: usize,
    gameplay_director: usize,
}

/// The option, as the menu or the settings file say.
static SETTING: AtomicBool = AtomicBool::new(false);
/// First person in play this session (the option, or the native prompt's
/// choice while the option is on).
static ON: AtomicBool = AtomicBool::new(false);
/// We put the view in first person and have not given it back.
static APPLIED: AtomicBool = AtomicBool::new(false);
/// The native prompt's `CanActivate()` refusal was patched at the start.
static PROMPT_UNLOCKED: AtomicBool = AtomicBool::new(false);
/// A step panicked: nothing more is done for the rest of the run.
static FAILED: AtomicBool = AtomicBool::new(false);
static STATE: AtomicU8 = AtomicU8::new(NOT_TRIED);
/// For the log: first-person entries and returns to third person we made.
static ENTERED: AtomicU32 = AtomicU32::new(0);
static RESTORED: AtomicU32 = AtomicU32::new(0);
static VS_RT: OnceLock<ViewStateRuntime> = OnceLock::new();

thread_local! {
    static VS_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

/// Sets the option (`crate::settings`: the file at the start, the menus
/// after). The session's state follows it.
pub fn set(on: bool) {
    SETTING.store(on, Ordering::Release);
    ON.store(on, Ordering::Release);
}

fn setting() -> bool {
    SETTING.load(Ordering::Acquire)
}

fn on() -> bool {
    ON.load(Ordering::Acquire)
}

/// FAVELA: whether the game's first-person view is in play this session (its hooks in and the
/// view asked for), for the first-person rows of the field of view (`crate::mechanics::fov`).
pub(crate) fn in_play() -> bool {
    on() && STATE.load(Ordering::Acquire) == INSTALLED
}

/// The text's key of the option's state for the menus, if there is one to say.
fn status_key(state: u8, setting: bool, unlocked: bool, on: bool) -> Option<&'static str> {
    match state {
        REFUSED => Some("status.first_person_unsupported"),
        INSTALLED if setting && !unlocked => Some("status.first_person_prompt_next_start"),
        INSTALLED if setting && !on => Some("status.first_person_third_this_session"),
        INSTALLED if setting => Some("status.first_person_on"),
        _ => None,
    }
}

/// How the option stands, for the menus (empty with nothing to say).
pub fn status() -> String {
    status_key(
        STATE.load(Ordering::Acquire),
        setting(),
        PROMPT_UNLOCKED.load(Ordering::Acquire),
        on(),
    )
    .map_or_else(String::new, |key| larp_core::i18n::text(key).to_owned())
}

/// No hooks for this image (`apps/larp`: none in the table for its hash).
pub fn refuse(why: &str) {
    STATE.store(REFUSED, Ordering::Release);
    tracing::warn!("first-person: {why}: nothing installed, the option first_person does nothing");
}

fn ptr_ok(addr: u64) -> bool {
    addr >= 0x10000 && addr < 0x0000_7FFF_FFFF_0000
}

struct ViewStateOps {
    set_view_mode: unsafe fn(*mut u8, u32),
    get_pref_dist: unsafe fn(*mut u8) -> u32,
    apply_dist_mode: unsafe fn(*mut u8, u32, u32),
    update_presets: unsafe fn(*mut u8),
    is_gameplay_dominant: fn() -> bool,
    native_fp_pressed: fn() -> bool,
}

fn title_native_fp_pressed() -> bool {
    let Some(rt) = VS_RT.get() else {
        return false;
    };
    // SAFETY: mapped prompt manager global (`+0xE94` count, `+0xE98` array) and `title+0x14C9A0`.
    unsafe {
        let mgr = (rt.prompt_mgr as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return false;
        }
        let count = (mgr as *const u8)
            .add(PROMPT_FIRED_COUNT_AT)
            .cast::<u32>()
            .read_unaligned();
        let list = (mgr as *const u8)
            .add(PROMPT_FIRED_LIST_AT)
            .cast::<u64>()
            .read_unaligned();
        if count == 0 || !ptr_ok(list) {
            return false;
        }
        let f = std::mem::transmute::<usize, extern "C" fn(u32, u64, u32) -> u8>(rt.prompt_fired);
        f(count, list, NATIVE_FP_PROMPT_HASH) != 0
    }
}

fn title_is_gameplay_dominant() -> bool {
    let Some(rt) = VS_RT.get() else {
        return false;
    };
    // SAFETY: mapped title globals (`ms_DominantRenderedDirector`, `ms_GameplayDirector`).
    unsafe {
        let dom = (rt.dominant_director as *const u64).read_unaligned();
        let gp = (rt.gameplay_director as *const u64).read_unaligned();
        gp != 0 && dom == gp
    }
}

/// Returns whether a camera-behavior AnimPostFX start is a redundant 1P transition
/// blink fired while the gameplay camera is already settled in first-person view
/// (and the option is on: `enabled`).
#[allow(clippy::too_many_arguments)]
fn should_suppress_cam_blink(
    enabled: bool,
    layer: u32,
    fx_hash: u32,
    fp_blink_hash: u32,
    gameplay_dominant: bool,
    gp_fp_active: bool,
    gp_switched_to_tp: bool,
    gp_switched_to_fp: bool,
) -> bool {
    enabled
        && layer == FP_BLINK_LAYER
        && fp_blink_hash != 0
        && fx_hash == fp_blink_hash
        && gameplay_dominant
        && gp_fp_active
        && !gp_switched_to_tp
        && !gp_switched_to_fp
}

unsafe extern "C" fn cam_postfx_start_entered(regs: *mut Regs) {
    // FAVELA: with the option off, nothing is looked at.
    if !setting() {
        return;
    }
    // SAFETY: `callhook` saved volatile registers; `rcx` is effect hash, `rdx` is layer.
    let regs = unsafe { &mut *regs };
    let layer = regs.rdx as u32;
    if layer != FP_BLINK_LAYER {
        return;
    }
    let Some(rt) = VS_RT.get() else {
        return;
    };
    // SAFETY: mapped gameplay director global and its metadata pointer (`title+0x420F3E0`).
    let suppress = unsafe {
        let gp = (rt.gameplay_director as *const u64).read_unaligned();
        if !ptr_ok(gp) {
            return;
        }
        let p = gp as *const u8;
        let meta = p.add(GP_META_AT).cast::<u64>().read_unaligned();
        if !ptr_ok(meta) {
            return;
        }
        let fp_blink_hash = (meta as *const u8)
            .add(GP_META_FP_BLINK_AT)
            .cast::<u32>()
            .read_unaligned();
        should_suppress_cam_blink(
            true,
            layer,
            regs.rcx as u32,
            fp_blink_hash,
            title_is_gameplay_dominant(),
            p.add(GP_FP_ACTIVE_AT).read() != 0,
            p.add(GP_SWITCHED_TO_TP_AT).read() != 0,
            p.add(GP_SWITCHED_TO_FP_AT).read() != 0,
        )
    };
    if suppress {
        // `title+0xB2CB00` returns immediately without locking when `hash == 0`.
        regs.rcx = 0;
    }
}

unsafe fn title_set_view_mode(vs: *mut u8, mode: u32) {
    if let Some(rt) = VS_RT.get() {
        // SAFETY: `rt.set_view_mode` is `SetViewMode(view_state *, u32)` on the update thread.
        unsafe {
            std::mem::transmute::<usize, extern "C" fn(*mut u8, u32)>(rt.set_view_mode)(vs, mode)
        };
    }
}

unsafe fn title_get_pref_dist(vs: *mut u8) -> u32 {
    if let Some(rt) = VS_RT.get() {
        // SAFETY: `rt.get_pref_dist` is `GetPreferredDistance(view_state *) -> u32` on the update thread.
        unsafe { std::mem::transmute::<usize, extern "C" fn(*mut u8) -> u32>(rt.get_pref_dist)(vs) }
    } else {
        DEFAULT_TP_DIST
    }
}

unsafe fn title_apply_dist_mode(vs: *mut u8, dist: u32, fallback_ac: u32) {
    if let Some(rt) = VS_RT.get() {
        // SAFETY: `rt.apply_dist_mode` is `ApplyDistanceMode(view_state *, u32, u32)` on the update thread.
        unsafe {
            std::mem::transmute::<usize, extern "C" fn(*mut u8, u32, u32)>(rt.apply_dist_mode)(
                vs,
                dist,
                fallback_ac,
            )
        };
    }
}

unsafe fn title_update_presets(vs: *mut u8) {
    if let Some(rt) = VS_RT.get() {
        // SAFETY: `rt.update_presets` is `UpdatePresets(view_state *)` on the update thread.
        unsafe { std::mem::transmute::<usize, extern "C" fn(*mut u8)>(rt.update_presets)(vs) };
    }
}

/// Whether a count is one the log shows (the first few, then powers of two).
fn logged(n: u32) -> bool {
    n <= 2 || n.is_power_of_two()
}

/// Applies one-shot native first-person transitions inside `view_state::Update`
/// right where the title's own 1P toggle input runs (after preset restore and
/// `title+0x20B9640`, before override apply and suppression handling).
///
/// # Safety
/// `vs` is the live view-state object matching `layout` on the update thread.
unsafe fn step_view_state(vs: *mut u8, layout: &ViewStateLayout, ops: &ViewStateOps) {
    let setting = setting();
    // FAVELA: the option off and nothing of ours to give back: nothing is
    // read, nothing of the title's is called.
    if !setting && !APPLIED.load(Ordering::Relaxed) {
        return;
    }
    // SAFETY: caller guarantees `vs` is a valid live view-state matching `layout`.
    unsafe {
        let mode_ptr = vs.add(layout.mode_at).cast::<u32>();
        let override_target = vs
            .add(layout.override_target_at)
            .cast::<i32>()
            .read_unaligned();
        let suppress_frame = vs.add(layout.suppress_frame_at).read();
        let suspended_fp_ptr = vs.add(layout.suspended_fp_at);
        let override_active = vs.add(layout.override_active_at).read();
        let pref_tp_ptr = vs.add(layout.pref_tp_at);
        let ped_forbids_fp = vs.add(layout.ped_forbids_fp_at).read();
        let user_toggled_ptr = vs.add(layout.user_toggled_at);
        let use_pref_dist = vs.add(layout.use_pref_dist_at).read();
        let director_override = vs.add(layout.director_override_at).read();

        let ext_suppress = {
            let owner = vs
                .add(layout.suppress_owner_at)
                .cast::<u64>()
                .read_unaligned();
            let flag_ptr = vs
                .add(layout.suppress_flag_ptr_at)
                .cast::<u64>()
                .read_unaligned();
            owner != 0 && ptr_ok(flag_ptr) && (flag_ptr as *const u8).read_unaligned() != 0
        };

        let mode = mode_ptr.read_unaligned();
        let suspended_fp = suspended_fp_ptr.read();
        let gameplay_dominant = (ops.is_gameplay_dominant)();

        let blocked_for_entry = suppress_frame != 0
            || ped_forbids_fp != 0
            || (override_active != 0 && override_target == THIRD_PERSON as i32);
        let suppressed =
            blocked_for_entry || suspended_fp != 0 || director_override != 0 || ext_suppress;

        // Mirror `view_state::Update`'s native prompt guards before syncing the
        // session's state, then let the title's own prompt handler apply the
        // toggle right below. FAVELA: only while the option is on (the prompt
        // is registered only then), and for the session only: the option
        // stays as the player set it.
        if setting && (ops.native_fp_pressed)() {
            if director_override == 0 {
                if mode == THIRD_PERSON {
                    if !blocked_for_entry {
                        ON.store(true, Ordering::Release);
                        APPLIED.store(true, Ordering::Relaxed);
                        tracing::info!(
                            "first-person: the game's own prompt switched to first person (this session only)"
                        );
                    }
                } else {
                    ON.store(false, Ordering::Release);
                    APPLIED.store(false, Ordering::Relaxed);
                    tracing::info!(
                        "first-person: the game's own prompt switched to third person (this session only; the option stays on)"
                    );
                }
            }
            return;
        }

        if setting && on() {
            let applied = APPLIED.load(Ordering::Relaxed);
            // Wait until gameplay camera is dominant (skipping boot/AFK cinematics,
            // cutscenes, wardrobe/barber scripted cameras), then enter or restore 1P.
            // The title disables 3P distance cycling (`+0x84 = 0`) while `mode == 2`,
            // so only `NATIVE_FP_PROMPT_HASH` (handled above) exits 1P from in-game.
            if gameplay_dominant && !suppressed && (!applied || mode == THIRD_PERSON) {
                (ops.set_view_mode)(vs, FIRST_PERSON);
                user_toggled_ptr.write(1);
                pref_tp_ptr.write(0);
                (ops.update_presets)(vs);
                APPLIED.store(true, Ordering::Relaxed);
                let n = ENTERED.fetch_add(1, Ordering::Relaxed) + 1;
                if n == 1 {
                    // The proof line: the option acts in this run.
                    tracing::info!(
                        was = mode,
                        "first-person: active: the game's own first-person view applied on the gameplay camera (SetViewMode 2; cutscenes and scripted cameras keep theirs and come back to it)"
                    );
                } else if logged(n) {
                    tracing::info!(
                        times = n,
                        was = mode,
                        "first-person: first person applied again (after a cutscene, a scripted camera or a load)"
                    );
                }
            }
            return;
        }

        if !APPLIED.load(Ordering::Relaxed) {
            return;
        }

        suspended_fp_ptr.write(0);
        if !gameplay_dominant || director_override != 0 {
            return;
        }

        // Given back once: from here on the option off leaves the view alone.
        APPLIED.store(false, Ordering::Relaxed);
        (ops.set_view_mode)(vs, THIRD_PERSON);
        if use_pref_dist != 0 {
            let dist = (ops.get_pref_dist)(vs);
            (ops.apply_dist_mode)(vs, if dist == 0 { DEFAULT_TP_DIST } else { dist }, 1);
        }
        user_toggled_ptr.write(1);
        pref_tp_ptr.write(1);
        (ops.update_presets)(vs);
        let n = RESTORED.fetch_add(1, Ordering::Relaxed) + 1;
        if logged(n) {
            tracing::info!(
                times = n,
                "first-person: option off: the view given back to third person once"
            );
        }
    }
}

unsafe extern "C" fn view_state_pre_toggle_entered(regs: *mut Regs) {
    // SAFETY: `callhook` saved volatile registers; `rcx` is `view_state *this`.
    let regs = unsafe { &mut *regs };
    // FAVELA: the option off and nothing to give back: the call goes as it was.
    if FAILED.load(Ordering::Relaxed) || (!setting() && !APPLIED.load(Ordering::Relaxed)) {
        return;
    }
    let Some(rt) = VS_RT.get() else {
        return;
    };
    if !ptr_ok(regs.rcx) {
        return;
    }
    VS_CALLS.with(|c| c.borrow_mut().push((regs.ret, regs.rcx)));
    regs.ret = rt.after_stub as u64;
}

unsafe extern "C" fn view_state_pre_toggle_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, vs)) = VS_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: `after_stub` stack return slot.
    unsafe { *slot = ret };
    let Some(rt) = VS_RT.get() else {
        return;
    };
    if FAILED.load(Ordering::Relaxed) {
        return;
    }
    const OPS: ViewStateOps = ViewStateOps {
        set_view_mode: title_set_view_mode,
        get_pref_dist: title_get_pref_dist,
        apply_dist_mode: title_apply_dist_mode,
        update_presets: title_update_presets,
        is_gameplay_dominant: title_is_gameplay_dominant,
        native_fp_pressed: title_native_fp_pressed,
    };
    // (Nothing of ours may unwind into the title.)
    // SAFETY: `vs` is the live view-state object on the update thread.
    let stepped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe {
        step_view_state(vs as *mut u8, &rt.layout, &OPS)
    }));
    if stepped.is_err() && !FAILED.swap(true, Ordering::Relaxed) {
        tracing::error!("first-person: a step panicked; the option does nothing more in this run");
    }
}

fn should_inject_native_fp_prompt(enabled: bool, mgr: u64, existing_hash: u32, ctx: u64) -> bool {
    enabled && ptr_ok(mgr) && ptr_ok(ctx) && existing_hash != NATIVE_FP_PROMPT_HASH
}

/// Injects `NATIVE_FP_PROMPT_HASH` (`0x5596a781`) before `redirect_call` lets the
/// hooked `0xb36375c2` camera-cycle `RegisterPrompt` call proceed unmodified.
/// FAVELA: only while the option is on.
unsafe extern "C" fn register_prompt_entered(regs: *mut Regs) {
    let Some(rt) = VS_RT.get() else {
        return;
    };
    // SAFETY: `callhook` saved volatile registers; `rcx` is prompt manager, `rdx` is hash, `r8` is context.
    let r = unsafe { &*regs };
    let enabled =
        setting() && PROMPT_UNLOCKED.load(Ordering::Relaxed) && !FAILED.load(Ordering::Relaxed);
    if !should_inject_native_fp_prompt(enabled, r.rcx, r.rdx as u32, r.r8) {
        return;
    }
    // SAFETY: same `RegisterPrompt(mgr, hash, ctx)` signature as the hooked call site (`title+0x417E80`).
    unsafe {
        std::mem::transmute::<usize, extern "C" fn(u64, u32, u64) -> u64>(rt.register_prompt)(
            r.rcx,
            NATIVE_FP_PROMPT_HASH,
            r.r8,
        );
    }
}

/// `call target` at `site` (RVAs), as its five bytes.
fn call_bytes(site: usize, target: usize) -> Option<[u8; 5]> {
    let rel = i32::try_from(target as i64 - (site as i64 + 5)).ok()?;
    let r = rel.to_le_bytes();
    Some([0xE8, r[0], r[1], r[2], r[3]])
}

/// Every place the hooks use, with its bytes in build 1.0.2.1 and its name for the log.
fn expected(p: &FirstPersonHooks) -> Vec<(usize, Vec<u8>, String)> {
    let mut places = Vec::new();
    for (what, call, target, setup) in [
        (
            "the view state's call before its 1P toggle",
            p.view_state_pre_toggle_call,
            p.view_state_pre_toggle_target,
            p.view_state_pre_toggle_setup,
        ),
        (
            "the camera prompt's registration call",
            p.register_prompt_call,
            p.register_prompt_target,
            p.register_prompt_setup,
        ),
        (
            "the camera PostFX start call",
            p.cam_postfx_start_call,
            p.cam_postfx_start_target,
            p.cam_postfx_start_setup,
        ),
    ] {
        let mut bytes = setup.to_vec();
        match call_bytes(call, target) {
            Some(c) => bytes.extend(c),
            // (Out of reach: no image has it; compared as a byte no call starts with.)
            None => bytes.push(0),
        }
        places.push((call - setup.len(), bytes, what.to_owned()));
    }
    places.push((
        p.native_prompt_allow_patch,
        PROMPT_REFUSAL.to_vec(),
        "the 1P prompt's refusal".to_owned(),
    ));
    for e in p.entries {
        places.push((
            e.rva,
            e.bytes.to_vec(),
            format!("the title's function at +{:#x}", e.rva),
        ));
    }
    places
}

/// Which place differs from build 1.0.2.1, by `read` (an RVA and how many
/// bytes; `None` if not in the image), and what is there.
fn differing(
    p: &FirstPersonHooks,
    read: &dyn Fn(usize, usize) -> Option<Vec<u8>>,
) -> Option<String> {
    expected(p).into_iter().find_map(|(rva, bytes, what)| {
        let found = read(rva, bytes.len());
        (found.as_deref() != Some(&bytes[..]))
            .then(|| format!("{what} (title+{rva:#x}: {found:02x?}, expected {bytes:02x?})"))
    })
}

/// The mapped image's size, from its headers.
///
/// # Safety
/// `base` is a mapped image.
unsafe fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// Installs the native `view_state::Update` hooks, the title's native 1P/3P
/// prompt (unlocked only with the option on at this start) and the
/// suppression of redundant 1P transition blinks, if every place used is
/// build 1.0.2.1's; else changes nothing and says so. The hooks act only
/// while the option is on (and once more to give the view back).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet; `p` is the
/// table of this image's build (by its hash).
pub unsafe fn install(base: usize, p: &FirstPersonHooks) {
    // SAFETY: the caller's mapped image.
    let size = unsafe { image_size(base) };
    let read = |rva: usize, n: usize| {
        // SAFETY: inside the mapped image, whose headers gave its size.
        rva.checked_add(n)
            .is_some_and(|end| end <= size)
            .then(|| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec())
    };
    if let Some(what) = differing(p, &read) {
        refuse(&format!(
            "{what} differs from build 1.0.2.1 (another build?)"
        ));
        return;
    }
    let after_stub = match callhook::after_stub(view_state_pre_toggle_returned) {
        Ok(stub) => stub,
        Err(e) => {
            refuse(&format!("no return stub for the view state ({e:#})"));
            return;
        }
    };
    let _ = VS_RT.set(ViewStateRuntime {
        layout: p.view_state_layout,
        after_stub,
        set_view_mode: base + p.set_view_mode,
        get_pref_dist: base + p.get_pref_dist,
        apply_dist_mode: base + p.apply_dist_mode,
        update_presets: base + p.update_presets,
        register_prompt: base + p.register_prompt_target,
        prompt_fired: base + p.prompt_fired,
        prompt_mgr: base + p.prompt_mgr,
        dominant_director: base + p.dominant_director,
        gameplay_director: base + p.gameplay_director,
    });

    // The primary `view_state::Update` hook first; the rest only if it is in.
    // SAFETY: caller guarantees mapped image before title threads start; `redirect_call` verifies call target.
    if let Err(e) = unsafe {
        callhook::redirect_call(
            base + p.view_state_pre_toggle_call,
            base + p.view_state_pre_toggle_target,
            view_state_pre_toggle_entered,
        )
    } {
        refuse(&format!(
            "the view state's hook at title+{:#x} was not placed ({e:#})",
            p.view_state_pre_toggle_call
        ));
        return;
    }

    // The native 1P prompt (`NATIVE_FP_PROMPT_HASH`): its `CanActivate()` refusal
    // `0x198` made `1`, and its registration, only with the option on at this start.
    let mut prompt = "left locked (the option is off at this start)";
    if setting() {
        // SAFETY: mapped image before title threads start; `patch_bytes` verifies expected instruction bytes.
        match unsafe {
            callhook::patch_bytes(
                base + p.native_prompt_allow_patch,
                &PROMPT_REFUSAL,
                &PROMPT_ALLOW,
            )
        } {
            // SAFETY: as above; `redirect_call` verifies the call's target.
            Ok(()) => match unsafe {
                callhook::redirect_call(
                    base + p.register_prompt_call,
                    base + p.register_prompt_target,
                    register_prompt_entered,
                )
            } {
                Ok(()) => {
                    PROMPT_UNLOCKED.store(true, Ordering::Release);
                    prompt = "unlocked and registered while the option is on";
                }
                Err(e) => {
                    // (Unlocked but never registered: nothing shows it.)
                    tracing::warn!(error = %e, "first-person: the native 1P prompt's registration hook was not placed; no prompt");
                    prompt = "not registered (see the line above)";
                }
            },
            Err(e) => {
                tracing::warn!(error = %e, "first-person: the native 1P prompt was not unlocked; no prompt");
                prompt = "not unlocked (see the line above)";
            }
        }
    }

    // SAFETY: mapped image before title threads start; `redirect_call` verifies call target.
    let blink = match unsafe {
        callhook::redirect_call(
            base + p.cam_postfx_start_call,
            base + p.cam_postfx_start_target,
            cam_postfx_start_entered,
        )
    } {
        Ok(()) => "in, acting while the option is on",
        Err(e) => {
            tracing::warn!(error = %e, "first-person: the camera blink suppression hook was not placed");
            "not placed"
        }
    };
    STATE.store(INSTALLED, Ordering::Release);
    tracing::info!(
        option = if setting() { "on" } else { "off" },
        prompt,
        blink,
        "first-person: hooks in (build 1.0.2.1, every place compared; larpcity/larp #2767); with the option off nothing acts"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_LAYOUT: ViewStateLayout = ViewStateLayout {
        suppress_owner_at: 0x30,
        suppress_flag_ptr_at: 0x38,
        mode_at: 0x98,
        override_target_at: 0xA8,
        suppress_frame_at: 0xD3,
        suspended_fp_at: 0xD4,
        override_active_at: 0xD6,
        pref_tp_at: 0xD8,
        ped_forbids_fp_at: 0xDE,
        user_toggled_at: 0xDF,
        use_pref_dist_at: 0xE8,
        director_override_at: 0xE9,
    };

    unsafe fn mock_set_view_mode(vs: *mut u8, mode: u32) {
        // SAFETY: test-owned 0x100-byte buffer.
        unsafe { vs.add(0x98).cast::<u32>().write_unaligned(mode) };
    }

    unsafe fn mock_get_pref_dist(vs: *mut u8) -> u32 {
        // SAFETY: test-owned 0x100-byte buffer.
        unsafe { vs.add(0xBC).cast::<u32>().read_unaligned() }
    }

    unsafe fn mock_apply_dist_mode(vs: *mut u8, dist: u32, _fallback: u32) {
        // SAFETY: test-owned 0x100-byte buffer; records applied 3P distance at +0xAC.
        unsafe { vs.add(0xAC).cast::<u32>().write_unaligned(dist) };
    }

    static MOCK_GAMEPLAY_DOM: AtomicBool = AtomicBool::new(true);
    static MOCK_NATIVE_FP_PRESSED: AtomicBool = AtomicBool::new(false);
    static MOCK_PROMPT_ASKED: AtomicU32 = AtomicU32::new(0);

    unsafe fn mock_update_presets(_vs: *mut u8) {}

    fn mock_is_gameplay_dominant() -> bool {
        MOCK_GAMEPLAY_DOM.load(Ordering::Relaxed)
    }

    fn mock_native_fp_pressed() -> bool {
        MOCK_PROMPT_ASKED.fetch_add(1, Ordering::Relaxed);
        MOCK_NATIVE_FP_PRESSED.load(Ordering::Relaxed)
    }

    const MOCK_OPS: ViewStateOps = ViewStateOps {
        set_view_mode: mock_set_view_mode,
        get_pref_dist: mock_get_pref_dist,
        apply_dist_mode: mock_apply_dist_mode,
        update_presets: mock_update_presets,
        is_gameplay_dominant: mock_is_gameplay_dominant,
        native_fp_pressed: mock_native_fp_pressed,
    };

    fn make_vs() -> Vec<u8> {
        let mut buf = vec![0u8; 0x100];
        buf[0xA8..0xAC].copy_from_slice(&(-1i32).to_le_bytes());
        buf[0xBC..0xC0].copy_from_slice(&DEFAULT_TP_DIST.to_le_bytes());
        buf[0xD8] = 1;
        buf[0xE8] = 1;
        buf
    }

    fn rd32(buf: &[u8], off: usize) -> u32 {
        u32::from_le_bytes(buf[off..off + 4].try_into().unwrap())
    }

    fn wr32(buf: &mut [u8], off: usize, v: u32) {
        buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn wr64(buf: &mut [u8], off: usize, v: u64) {
        buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
    }

    fn step(vs: &mut [u8]) {
        // SAFETY: a test-owned buffer laid out as `TEST_LAYOUT`.
        unsafe { step_view_state(vs.as_mut_ptr(), &TEST_LAYOUT, &MOCK_OPS) };
    }

    #[test]
    fn native_view_state_toggle_handles_off_suppressions_session_prompt_and_exit() {
        let mut vs = make_vs();
        let ext_flag = AtomicU8::new(1);
        set(false);
        APPLIED.store(false, Ordering::Relaxed);
        MOCK_NATIVE_FP_PRESSED.store(false, Ordering::Relaxed);
        MOCK_GAMEPLAY_DOM.store(true, Ordering::Relaxed);
        MOCK_PROMPT_ASKED.store(0, Ordering::Relaxed);

        // Off at boot: view_state untouched, the title's prompt not even asked about.
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(vs[0xD8], 1);
        // FAVELA: a press of the native prompt with the option off changes nothing
        // (upstream turned the view on here: larp #4504).
        MOCK_NATIVE_FP_PRESSED.store(true, Ordering::Relaxed);
        step(&mut vs);
        assert!(!on());
        assert!(!APPLIED.load(Ordering::Relaxed));
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(MOCK_PROMPT_ASKED.load(Ordering::Relaxed), 0);
        // The title's own first-person moment (phone, inspecting) while off: left alone.
        wr32(&mut vs, 0x98, FIRST_PERSON);
        MOCK_NATIVE_FP_PRESSED.store(false, Ordering::Relaxed);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        wr32(&mut vs, 0x98, THIRD_PERSON);

        // On: boot cinematic (non-gameplay director) and ext_suppress defer 1P entry.
        MOCK_GAMEPLAY_DOM.store(false, Ordering::Relaxed);
        set(true);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        MOCK_GAMEPLAY_DOM.store(true, Ordering::Relaxed);
        wr64(&mut vs, 0x30, 0x1_0000);
        wr64(&mut vs, 0x38, ext_flag.as_ptr() as u64);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        ext_flag.store(0, Ordering::Relaxed);

        // Gameplay camera takes over with no suppressions: enters 1P.
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        assert_eq!(vs[0xD8], 0);
        assert_eq!(vs[0xDF], 1);

        // The native prompt in 1P under a director override: refused, still on.
        MOCK_NATIVE_FP_PRESSED.store(true, Ordering::Relaxed);
        vs[0xE9] = 1;
        step(&mut vs);
        assert!(on());
        vs[0xE9] = 0;
        // Allowed: third person for the session; the option stays on.
        step(&mut vs);
        assert!(!on());
        assert!(setting());
        assert!(!APPLIED.load(Ordering::Relaxed));
        // (The title's handler applies it.) No re-entry while the session says 3P.
        wr32(&mut vs, 0x98, THIRD_PERSON);
        MOCK_NATIVE_FP_PRESSED.store(false, Ordering::Relaxed);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);

        // Refused native 1P prompt in 3P (ped_forbids_fp, suppress_frame, override_to_3p)
        // does not flip the session's state.
        MOCK_NATIVE_FP_PRESSED.store(true, Ordering::Relaxed);
        for off in [0xDE, 0xD3] {
            vs[off] = 1;
            step(&mut vs);
            assert!(!on());
            vs[off] = 0;
        }
        vs[0xD6] = 1;
        wr32(&mut vs, 0xA8, THIRD_PERSON);
        step(&mut vs);
        assert!(!on());
        vs[0xD6] = 0;
        wr32(&mut vs, 0xA8, (-1i32) as u32);
        // Allowed: first person again for the session.
        step(&mut vs);
        assert!(on());
        assert!(APPLIED.load(Ordering::Relaxed));
        wr32(&mut vs, 0x98, FIRST_PERSON);
        MOCK_NATIVE_FP_PRESSED.store(false, Ordering::Relaxed);

        // Character swap sets suspended_fp and drops to 3P: we do not fight it.
        vs[0xDF] = 0;
        wr32(&mut vs, 0x98, THIRD_PERSON);
        vs[0xD4] = 1;
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(vs[0xDF], 0);

        // Wardrobe / save load resets to 3P with suspended_fp cleared: re-enters 1P.
        vs[0xD4] = 0;
        vs[0xD8] = 1;
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        assert_eq!(vs[0xD8], 0);

        // Turning off while non-gameplay director or director_override is active defers exit.
        set(false);
        MOCK_GAMEPLAY_DOM.store(false, Ordering::Relaxed);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        assert!(APPLIED.load(Ordering::Relaxed));
        MOCK_GAMEPLAY_DOM.store(true, Ordering::Relaxed);
        vs[0xE9] = 1;
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        vs[0xE9] = 0;

        // With `pref_dist == 0`, exiting falls back to `DEFAULT_TP_DIST`.
        wr32(&mut vs, 0xBC, 0);
        let asked = MOCK_PROMPT_ASKED.load(Ordering::Relaxed);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(rd32(&vs, 0xAC), DEFAULT_TP_DIST);
        assert_eq!(vs[0xD8], 1);
        assert!(!APPLIED.load(Ordering::Relaxed));
        assert_eq!(
            MOCK_PROMPT_ASKED.load(Ordering::Relaxed),
            asked,
            "off: the prompt is not asked about"
        );
        // Given back once: the title's own 1P moment afterwards is not forced back to 3P.
        wr32(&mut vs, 0x98, FIRST_PERSON);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        wr32(&mut vs, 0x98, THIRD_PERSON);

        // With `use_pref_dist == 0`, exiting skips `apply_dist_mode`.
        set(true);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), FIRST_PERSON);
        wr32(&mut vs, 0xAC, 99);
        vs[0xE8] = 0;
        set(false);
        step(&mut vs);
        assert_eq!(rd32(&vs, 0x98), THIRD_PERSON);
        assert_eq!(rd32(&vs, 0xAC), 99);
        set(false);
    }

    #[test]
    fn suppresses_1p_camera_blink_only_when_on_and_already_in_first_person() {
        const BLINK: u32 = 0xB3BB_5C45;
        // Settled in 1P on gameplay director: redundant phone / handheld transition blink is suppressed.
        assert!(should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            BLINK,
            BLINK,
            true,
            true,
            false,
            false
        ));
        // FAVELA: the option off: never.
        assert!(!should_suppress_cam_blink(
            false,
            FP_BLINK_LAYER,
            BLINK,
            BLINK,
            true,
            true,
            false,
            false
        ));
        // Third-person phone open/close keeps its blink.
        assert!(!should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            BLINK,
            BLINK,
            true,
            false,
            false,
            false
        ));
        // Active 3P <-> 1P switch frame keeps its blink.
        assert!(!should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            BLINK,
            BLINK,
            true,
            true,
            true,
            false
        ));
        assert!(!should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            BLINK,
            BLINK,
            true,
            true,
            false,
            true
        ));
        // Non-gameplay camera director (cutscene/wardrobe) is left alone.
        assert!(!should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            BLINK,
            BLINK,
            false,
            true,
            false,
            false
        ));
        // Unrelated PostFX hash or layer is left alone.
        assert!(!should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            0x1234_5678,
            BLINK,
            true,
            true,
            false,
            false
        ));
        assert!(!should_suppress_cam_blink(
            true, 0x0C, BLINK, BLINK, true, true, false, false
        ));
        assert!(!should_suppress_cam_blink(
            true,
            FP_BLINK_LAYER,
            0,
            0,
            true,
            true,
            false,
            false
        ));
    }

    #[test]
    fn native_fp_prompt_injection_only_when_on_guards_pointers_and_avoids_duplicate_hash() {
        const VALID_PTR: u64 = 0x1000_0000;
        const CAM_CYCLE_HASH: u32 = 0xB363_75C2;

        // Hooked 3P camera-cycle call injects the native 1P prompt once before proceeding with 0xb36375c2.
        assert!(should_inject_native_fp_prompt(
            true,
            VALID_PTR,
            CAM_CYCLE_HASH,
            VALID_PTR
        ));
        // FAVELA: the option off (or the prompt not unlocked): never registered.
        assert!(!should_inject_native_fp_prompt(
            false,
            VALID_PTR,
            CAM_CYCLE_HASH,
            VALID_PTR
        ));
        // Already registering the native 1P prompt hash skips injection to prevent duplication.
        assert!(!should_inject_native_fp_prompt(
            true,
            VALID_PTR,
            NATIVE_FP_PROMPT_HASH,
            VALID_PTR
        ));
        // Invalid manager or context pointers skip injection.
        assert!(!should_inject_native_fp_prompt(
            true,
            0,
            CAM_CYCLE_HASH,
            VALID_PTR
        ));
        assert!(!should_inject_native_fp_prompt(
            true,
            VALID_PTR,
            CAM_CYCLE_HASH,
            0
        ));
    }

    fn table() -> FirstPersonHooks {
        larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
            .and_then(|h| h.first_person)
            .expect("the build's entry")
    }

    #[test]
    fn the_calls_compared_are_the_bytes_of_the_players_1_0_2_1_image() {
        // Read in the player's own image (game_scarlett_master.exe, 12/12/2026), setup and call.
        let places = expected(&table());
        let at = |rva: usize| {
            places
                .iter()
                .find(|(r, _, _)| *r == rva)
                .map(|(_, b, _)| b.clone())
                .expect("compared")
        };
        assert_eq!(
            at(0x422_42B4),
            [
                0x48, 0x89, 0xF1, 0x48, 0x89, 0xFA, 0xE8, 0x81, 0x53, 0xE9, 0xFD
            ]
        );
        assert_eq!(
            at(0x422_4260),
            [
                0x48, 0x8B, 0x0D, 0xB1, 0xFB, 0x78, 0x06, 0xBA, 0xC2, 0x75, 0x63, 0xB3, 0x49, 0x89,
                0xD8, 0xE8, 0x0C, 0x3C, 0x1F, 0xFC
            ]
        );
        assert_eq!(
            at(0x423_8A72),
            [
                0x8B, 0x48, 0x10, 0x8B, 0x50, 0x14, 0xC6, 0x44, 0x24, 0x20, 0x00, 0xE8, 0x7E, 0x40,
                0x8F, 0xFC
            ]
        );
        assert_eq!(at(0x36C_A407), PROMPT_REFUSAL);
        assert_eq!(
            call_bytes(0x1000, 0x1000 + 5 + 0x10),
            Some([0xE8, 0x10, 0, 0, 0])
        );
        assert_eq!(call_bytes(0, usize::MAX >> 1), None);
    }

    #[test]
    fn the_expected_build_is_taken_and_any_byte_off_is_refused() {
        let p = table();
        let places = expected(&p);
        let image = |but: Option<(usize, usize)>| {
            let places = places.clone();
            move |rva: usize, n: usize| -> Option<Vec<u8>> {
                let (r, bytes, _) = places.iter().find(|(r, _, _)| *r == rva)?;
                let mut bytes = bytes.clone();
                if let Some((at, i)) = but
                    && at == *r
                {
                    bytes[i] ^= 1;
                }
                bytes.get(..n).map(<[u8]>::to_vec)
            }
        };
        assert_eq!(differing(&p, &image(None)), None);
        for (rva, bytes, what) in &places {
            for i in [0, bytes.len() - 1] {
                let found = differing(&p, &image(Some((*rva, i))));
                assert!(
                    found
                        .as_deref()
                        .is_some_and(|f| f.starts_with(what.as_str())),
                    "{what} byte {i}: {found:?}"
                );
            }
        }
        // A place outside the image: refused.
        assert!(differing(&p, &|_, _| None).is_some());
    }

    #[test]
    fn the_menus_say_how_it_stands() {
        assert_eq!(status_key(NOT_TRIED, true, false, true), None);
        assert_eq!(
            status_key(REFUSED, false, false, false),
            Some("status.first_person_unsupported")
        );
        assert_eq!(
            status_key(REFUSED, true, false, true),
            Some("status.first_person_unsupported")
        );
        assert_eq!(
            status_key(INSTALLED, false, true, false),
            None,
            "off: nothing to say"
        );
        assert_eq!(
            status_key(INSTALLED, true, false, true),
            Some("status.first_person_prompt_next_start")
        );
        assert_eq!(
            status_key(INSTALLED, true, true, false),
            Some("status.first_person_third_this_session")
        );
        assert_eq!(
            status_key(INSTALLED, true, true, true),
            Some("status.first_person_on")
        );
        for key in [
            "status.first_person_unsupported",
            "status.first_person_prompt_next_start",
            "status.first_person_third_this_session",
            "status.first_person_on",
        ] {
            assert!(larp_core::i18n::lookup(key).is_some(), "{key}");
        }
    }
}
