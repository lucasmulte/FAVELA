//! Compiled host pipelines kept on disk, one cached blob each.
//!
//! Each host pipeline's own cache, `GetCachedBlob`, is kept in a file of
//! its own, named by a hash of all that its host description holds
//! ([`name`]: kind, root signature, the translated shaders' code, which
//! changes when a translation does, and the graphics state), and handed
//! back at creation as `D3D12_CACHED_PIPELINE_STATE`. A pipeline is
//! written once, when it is made, and nothing written is written again.
//!
//! The host's pipeline library, which this replaced, is written whole at
//! every save: 5.35 GB with the pipelines of earlier translations in it,
//! over 79 s under Proton, and a run that ended before a save did lost all
//! it had compiled (two runs compiled the same 2,500 one after
//! the other).
//!
//! - An entry's name is split into its first two hex digits and the rest.
//!   Native Windows uses a directory for the adapter, driver and PIX mode,
//!   or keeps blobs in process if that identity is unavailable.
//!   Each file has a header of ours (a tag, the blob's length and a hash
//!   of it), then the host's blob. A file that is short, of another tag or
//!   whose hash does not match is counted as damaged and taken as absent.
//! - Entries are written once, by one writer thread below normal priority
//!   (two with eight logical processors or more, `LARP_BLOB_WRITERS`)
//!   fed by a channel, to a temporary name and renamed when complete: a
//!   file under an entry's name is always whole. The one lock shared with
//!   creation is the map of blobs still queued, held for a lookup, an
//!   insert or a removal and never over a disk call. What the queue holds
//!   when the process is killed is lost and compiled again by the next run.
//! - The bytes queued for the writers have a cap ([`pending_cap`]: 256 MiB
//!   with 16 GiB of RAM or less, 512 MiB up to 32 GiB, 1 GiB above;
//!   `LARP_BLOB_QUEUE_MB`): over it a creation waits for the writers before
//!   it queues its blob (after skuza-oss/vodka 9ce1d887, GPL-3.0). With room
//!   to spare it never waits; on a slow disk with little memory the queue
//!   no longer grows without end.
//! - Whether an entry is on disk can be told by an index of the entries'
//!   names, read at the start on a thread of its own ([`Index`],
//!   `LARP_BLOB_INDEX=1`, or `verify` to check it against the disk), instead
//!   of a look at the disk for each pipeline. Off by default until proved.
//! - The host refuses a blob of another adapter, driver or vkd3d-proton
//!   build (`D3D12_ERROR_ADAPTER_NOT_FOUND`, `D3D12_ERROR_DRIVER_VERSION_MISMATCH`,
//!   also for a blob it finds damaged) or of another description
//!   (`E_INVALIDARG`): vkd3d-proton's `d3d12_cached_pipeline_state_validate`.
//!   The pipeline is then created without it, the code counted, and the
//!   entry replaced.
//!   Under vkd3d-proton each such host has a folder of its own
//!   ([`vkd3d_host`]), so only a blob it finds damaged is refused there.
//! - Under vkd3d-proton a pipeline made without a library has a
//!   `VkPipelineCache` of its own, and its blob holds that cache's data and
//!   the pipeline's SPIR-V, while vkd3d-proton keeps no cache of its own
//!   ([`prepare_host`]); with its own cache a blob holds no driver data.
//! - The list of the title's creations (`created`) is appended to by the
//!   writer (at most every 20 s, from the sweep), and at the end.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

#[cfg(test)]
#[path = "blobs/hardware_test.rs"]
mod hardware_test;
#[cfg(test)]
#[path = "blobs/samplers_test.rs"]
mod samplers_test;
#[cfg(test)]
#[path = "blobs/tests.rs"]
mod tests;

/// The cache's folder for pipelines: driver blob directories under it, the
/// lists of the title's creations (`super::created`) beside them.
static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Keeps compiled pipelines and the lists of the title's creations in
/// `dir` from now on.
pub fn use_pipeline_cache(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// The folder they are kept in, if any.
pub(crate) fn dir() -> Option<&'static PathBuf> {
    DIR.get()
}

/// The persistent properties of the device used to create native blobs.
#[derive(Clone, Copy)]
pub(crate) struct WindowsIdentity {
    pub(crate) adapter: [u8; 32],
    pub(crate) driver: u64,
    pub(crate) pix: bool,
}

static WINDOWS_IDENTITY: OnceLock<Option<WindowsIdentity>> = OnceLock::new();

/// Called once the native device and its capture mode have been selected.
pub(crate) fn set_windows_identity(identity: Option<WindowsIdentity>) {
    let _ = WINDOWS_IDENTITY.set(identity);
}

/// The name of the folder of a native Windows device's entries (also the launcher's
/// `prep-check`'s, `crate::host::blob_folder_probe`).
pub(crate) fn windows_folder(identity: &WindowsIdentity) -> String {
    let adapter = blake3::Hash::from_bytes(identity.adapter);
    let mode = if identity.pix { "pix" } else { "plain" };
    format!("blobs-windows-v1-{adapter}-{:016x}-{mode}", identity.driver)
}

enum Scope<'a> {
    NativeWindows(Option<WindowsIdentity>),
    Wine { pix: bool, vkd3d: Option<&'a str> },
}

type Pending = Mutex<HashMap<String, Arc<[u8]>>>;

struct Store {
    entries: Option<PathBuf>,
    /// Entries awaiting the writer, or retained for this process when the
    /// native device's identity could not be established.
    pending: Arc<Pending>,
    /// The names of the entries on disk, once read ([`Index`]); none when
    /// it is off (`LARP_BLOB_INDEX`).
    index: Option<Arc<Index>>,
    index_mode: IndexMode,
}

impl Store {
    fn new(root: &Path, scope: Scope<'_>) -> Self {
        let entries = match scope {
            Scope::NativeWindows(Some(identity)) => Some(root.join(windows_folder(&identity))),
            Scope::NativeWindows(None) => None,
            Scope::Wine { pix: true, .. } => Some(root.join("blobs-pix")),
            Scope::Wine { pix: false, vkd3d: Some(host) } => Some(root.join(format!("blobs-{host}"))),
            Scope::Wine { pix: false, vkd3d: None } => Some(root.join("blobs")),
        };
        Self { entries, pending: Arc::default(), index: None, index_mode: IndexMode::Off }
    }

    /// Whether the entry named `name` is queued or on disk: the queue, then
    /// the index once it is read, else a look at the disk.
    fn on_disk(&self, name: &str) -> bool {
        if self.pending.lock().unwrap_or_else(|e| e.into_inner()).contains_key(name) {
            return true;
        }
        let Some(dir) = self.entries.as_ref() else { return false };
        let on_disk = || std::fs::metadata(path_of(dir, name)).is_ok_and(|m| m.is_file() && m.len() > HEADER as u64);
        let indexed = self.index.as_ref().and_then(|index| index.contains(name));
        match (indexed, self.index_mode) {
            (Some(indexed), IndexMode::Verify) => {
                let found = on_disk();
                if found != indexed && INDEX_DISAGREED.fetch_add(1, Relaxed) < 8 {
                    tracing::warn!(name, indexed, on_disk = found, "pipeline blobs: the index and the disk disagree (LARP_BLOB_INDEX=verify)");
                }
                found
            }
            (Some(indexed), _) => indexed,
            (None, _) => on_disk(),
        }
    }
}

fn store() -> Option<&'static Store> {
    static STORE: OnceLock<Store> = OnceLock::new();
    let dir = DIR.get()?;
    let native = if crate::host::on_wine() { None } else { Some(WINDOWS_IDENTITY.get()?) };
    Some(STORE.get_or_init(|| {
        let scope = match native {
            Some(identity) => Scope::NativeWindows(*identity),
            None => {
                let pix = crate::pix::capturing();
                let vkd3d = if pix { None } else { vkd3d_host() };
                Scope::Wine { pix, vkd3d }
            }
        };
        let mut store = Store::new(dir, scope);
        if let Some(entries) = store.entries.clone() {
            tracing::debug!(folder = %entries.display(), "pipeline blobs: scoped entries");
            let mode = index_mode();
            if mode != IndexMode::Off {
                let index = Arc::new(Index::new());
                Index::start(&index, entries);
                store.index = Some(index);
                store.index_mode = mode;
            }
        } else {
            tracing::warn!("pipeline blobs: the native adapter or driver identity is unavailable, blobs are kept in this process");
        }
        store
    }))
}

/// Under vkd3d-proton, what it takes a cached blob by, as 16 hex digits:
/// a hash of the blob header's version, vendor and device, its build, its
/// shader interface key and the driver's cache UUID
/// (`struct vkd3d_pipeline_blob`, `d3d12_cached_pipeline_state_validate`:
/// a blob that differs in one of them is refused), read from the blob of
/// a pipeline of our own (`crate::indirect::own_pipeline`). `None` on
/// Windows, where a blob's layout is the driver's own, and if that
/// pipeline or its blob is not to be had.
///
/// The entries of each such host are in a folder of their own, so a run
/// of one neither is refused the other's nor writes its own over them:
/// the interface key differs by `VKD3D_CONFIG` (`fault`,
/// `descriptor_qa_checks`) and by the extensions left to vkd3d-proton
/// (`VKD3D_DISABLE_EXTENSIONS`), the UUID by driver version. In one folder,
/// 818 compute pipelines of one run were refused the blobs an earlier run
/// of another interface key had written under their names, and compiled
/// for 5 s each at the load.
fn vkd3d_host() -> Option<&'static str> {
    static HOST: OnceLock<Option<String>> = OnceLock::new();
    HOST.get_or_init(|| {
        if !crate::host::on_wine() {
            return None;
        }
        let Some(pso) = crate::indirect::own_pipeline() else {
            tracing::warn!("pipeline blobs: no pipeline of ours to read the host from, the entries are in `blobs`");
            return None;
        };
        // SAFETY: a live pipeline; the header is copied out before the blob is let go.
        let header = unsafe { pso.GetCachedBlob() }.ok().and_then(|blob| {
            // SAFETY: the blob's own bytes, alive until it is released.
            let bytes =
                unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize()) };
            // Version, vendor, device (12 bytes), a checksum of the
            // contents (4), then build, interface key and UUID (32).
            (bytes.len() >= 48).then(|| [&bytes[..12], &bytes[16..48]].concat())
        });
        let Some(header) = header else {
            tracing::warn!("pipeline blobs: no cached blob of our own pipeline to read the host from, the entries are in `blobs`");
            return None;
        };
        // FNV-1a, 64 bits.
        let hash = header.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
        let word = |at: usize| u64::from_le_bytes(header[at..at + 8].try_into().unwrap_or_default());
        let host = format!("{hash:016x}");
        tracing::info!(
            folder = %format!("blobs-{host}"),
            build = %format!("{:x}", word(12)),
            interface_key = %format!("{:x}", word(20)),
            cache_uuid = %header[28..44].iter().map(|b| format!("{b:02x}")).collect::<String>(),
            "pipeline blobs: this host's entries (vkd3d-proton's build, its shader interface key and the driver's cache UUID)"
        );
        Some(host)
    })
    .as_deref()
}

/// Appends the title's creations the list on disk lacks
/// (`super::created::save`), and says so.
pub(crate) fn save_created() {
    match super::created::save() {
        Some(Ok((new, listed))) if new > 0 => {
            tracing::debug!(new, listed, "pipeline creations: listed for the next start")
        }
        Some(Err(e)) => tracing::warn!(error = %e, "pipeline creations: the list for the next start is not saved"),
        _ => {}
    }
}

/// The option of vkd3d-proton's `VKD3D_CONFIG` that has it keep compiled
/// pipelines in the application's library.
const APP_CACHE: &str = "pipeline_library_app_cache";

/// Called before the host device is made: under Wine (vkd3d-proton), with
/// pipelines kept on disk, asks vkd3d-proton to keep no cache of its own,
/// so that a pipeline's cached blob holds what it is made from.
///
/// vkd3d-proton keeps a shader cache of its own (`vkd3d-proton.cache` in
/// the working folder) and then gives the application a library of names
/// only: it enforces `global_pipeline_cache` (`device_workarounds.c`,
/// "shader_cache is used, global_pipeline_cache is enforced"), with which
/// `CreatePipelineLibrary` stores neither the SPIR-V nor the driver's
/// compiled pipeline (`d3d12_device_CreatePipelineLibrary`). Its own cache
/// on an NVIDIA card holds shader module identifiers only (2,407 entries of
/// 200 bytes in one), which answer only while the driver's cache
/// still has the pipeline; else the DXIL is converted and compiled again.
/// Measured offline under Proton on the RTX 5090 with the driver's cache
/// off, 11 compute pipelines, made by one process and loaded by the next:
/// as before, a library of 1,816 bytes and every load as slow as a compile
/// (1.7-2.6 s for the 300 KB programs); with this option, 4.2 MB and each
/// load 1-23 ms. A pipeline made without a library then has a
/// `VkPipelineCache` of its own, and its cached blob holds that cache's
/// data and the pipeline's SPIR-V (`vkd3d_serialize_pipeline_state`).
/// vkd3d-proton reads `VKD3D_CONFIG` once, when the first
/// device is made, from this process's environment.
pub(crate) fn prepare_host() {
    if DIR.get().is_none() || !crate::host::on_wine() {
        return;
    }
    let config = std::env::var("VKD3D_CONFIG").unwrap_or_default();
    if config.split([',', ';']).any(|o| o.trim() == APP_CACHE) {
        return;
    }
    let config = if config.trim().is_empty() { APP_CACHE.to_owned() } else { format!("{config},{APP_CACHE}") };
    // SAFETY: on Windows the standard library sets the variable under its
    // own lock with SetEnvironmentVariableW, which is safe to call while
    // other threads run; nothing holds a pointer into the environment.
    unsafe { std::env::set_var("VKD3D_CONFIG", &config) };
    tracing::info!(
        config,
        "vkd3d-proton: keeps compiled pipelines in their cached blobs, not in a cache of its own"
    );
}

/// Host pipelines made, and created from their blobs, since the start.
pub(crate) static MADE: AtomicU64 = AtomicU64::new(0);
pub(crate) static LOADED: AtomicU64 = AtomicU64::new(0);

/// The pipeline creations running now: thread, what (load, make), the
/// pipeline, and since when (`crate::host::now_us`).
static CALLS: Mutex<Vec<(u32, &'static str, String, u64)>> = Mutex::new(Vec::new());

thread_local! {
    /// The pipeline this thread is making (its shaders), for [`CALLS`] and the compiler guard's
    /// lines.
    static LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// The title pipeline key (`make::Pending::key`) this thread is making, for the compiler
    /// guard's lines.
    static PIPELINE_KEY: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Names the pipeline this thread makes next: its shaders.
pub(crate) fn label(text: String) {
    LABEL.with(|l| *l.borrow_mut() = text);
}

/// The pipeline this thread is making ([`label`]).
fn label_now() -> String {
    LABEL.with(|l| l.borrow().clone())
}

/// Records the title pipeline key (`make::Pending::key`) this thread makes next.
pub(crate) fn pipeline_key(key: &str) {
    PIPELINE_KEY.with(|k| {
        let mut slot = k.borrow_mut();
        slot.clear();
        slot.push_str(key);
    });
}

/// The title pipeline key this thread is making ([`pipeline_key`]).
fn pipeline_key_now() -> String {
    PIPELINE_KEY.with(|k| k.borrow().clone())
}

// The compiler guard (`LARP_COMPILER_GUARD`) and the creation log (`LARP_LOG_PIPELINE_COMPILE`):
// port of iceboerg00/larp-amd fdfe2bd8 (pull request 584, by Gabriel), GPL-3.0-or-later; adapted
// on 2026-12-14 for FAVELA: generic over the created object (this module's tests make other
// things than pipelines), the default by the host's vendor (`crate::amdgen::Vendor`), and the
// proof line under `larp_gpu::host`. As larp-amd 470523ce narrowed it, only a fault inside AMD's
// driver compiler (`amdxc64.dll`) is caught (`seh_guard.c`); any other still ends the run.

/// What `larp_seh_call` (`d3d12ma/seh_guard.c`) says of a fault it caught.
#[repr(C)]
#[derive(Default)]
struct SehFault {
    code: u32,
    access_kind: u32,
    address: u64,
    access_address: u64,
}

unsafe extern "C" {
    fn larp_seh_call(
        f: unsafe extern "C" fn(*mut std::ffi::c_void),
        ctx: *mut std::ffi::c_void,
        fault: *mut SehFault,
        any_module: i32,
    ) -> i32;
}

/// What `LARP_COMPILER_GUARD` asks: `1`/`on` on, `0`/`off` off, unset (or a word not
/// understood) by the vendor.
fn parse_compiler_guard(value: Option<&str>) -> Option<bool> {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "true") => Some(true),
        Some("0" | "off" | "false") => Some(false),
        _ => None,
    }
}

/// Whether the guard is on for `asked` on a card of `vendor`: unset, on AMD (the faults of
/// `amdxc64.dll` it was made for: an RX 9070 XT played on, 9677 pipelines made after one) and,
/// since 22/12, on Intel (`igc64.dll`, UNTESTED there; larp-more-better guards it too); NVIDIA
/// unchanged unless asked.
fn compiler_guard_for(asked: Option<bool>, vendor: crate::amdgen::Vendor) -> bool {
    asked.unwrap_or(matches!(vendor, crate::amdgen::Vendor::Amd | crate::amdgen::Vendor::Intel))
}

/// Whether `Create*PipelineState` calls run inside the SEH guard (`LARP_COMPILER_GUARD`).
fn compiler_guard_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let vendor = crate::amdgen::Vendor::of_host_now();
        let on = compiler_guard_for(parse_compiler_guard(std::env::var("LARP_COMPILER_GUARD").ok().as_deref()), vendor);
        tracing::info!(
            target: "larp_gpu::host",
            on,
            vendor = vendor.name(),
            "pipelines: SEH guard around host Create*PipelineState (LARP_COMPILER_GUARD: AMD and Intel on, others off unless set)"
        );
        on
    })
}

enum CompileLog {
    Off,
    Stderr,
    File(Mutex<std::fs::File>),
}

/// `LARP_LOG_PIPELINE_COMPILE`: `1`/`stderr` (or a file path) writes and flushes the pipeline
/// key and its shaders right before each `Create*PipelineState`.
fn compile_log() -> &'static CompileLog {
    static LOG: OnceLock<CompileLog> = OnceLock::new();
    LOG.get_or_init(|| {
        let Some(raw) = std::env::var("LARP_LOG_PIPELINE_COMPILE").ok() else {
            return CompileLog::Off;
        };
        let v = raw.trim();
        if v.is_empty() || v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") {
            return CompileLog::Off;
        }
        if v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("stderr") {
            tracing::info!(target: "larp_gpu::host", "pipelines: pre-compile hash logging to stderr (LARP_LOG_PIPELINE_COMPILE)");
            return CompileLog::Stderr;
        }
        match std::fs::OpenOptions::new().create(true).append(true).open(v) {
            Ok(f) => {
                tracing::info!(target: "larp_gpu::host", path = v, "pipelines: pre-compile hash logging to file (LARP_LOG_PIPELINE_COMPILE)");
                CompileLog::File(Mutex::new(f))
            }
            Err(e) => {
                tracing::warn!(path = v, error = %e, "pipelines: LARP_LOG_PIPELINE_COMPILE open failed, logging to stderr");
                CompileLog::Stderr
            }
        }
    })
}

fn flush_compile_line(line: &str) {
    use std::io::Write;
    match compile_log() {
        CompileLog::Off => {}
        CompileLog::Stderr => {
            let mut err = std::io::stderr().lock();
            let _ = writeln!(err, "{line}");
            let _ = err.flush();
        }
        CompileLog::File(file) => {
            let mut f = file.lock().unwrap_or_else(|e| e.into_inner());
            let _ = writeln!(f, "{line}");
            let _ = f.flush();
        }
    }
}

/// `module+offset` of a code address, for the guard's line.
fn locate_fault_address(address: usize) -> String {
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
        GetModuleHandleExW,
    };
    let mut module: HMODULE = std::ptr::null_mut();
    // SAFETY: asks which module holds `address`, without changing its count.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            address as *const u16,
            &mut module,
        )
    };
    if found == 0 {
        return format!("{address:#x}");
    }
    let mut path = [0u16; 260];
    // SAFETY: `module` is a loaded module; the buffer's length is passed.
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) };
    let path = String::from_utf16_lossy(&path[..len as usize]);
    let name = path.rsplit('\\').next().unwrap_or(&path);
    format!("{name}+{:#x}", address.saturating_sub(module as usize))
}

/// Runs `f` inside the SEH frame of `larp_seh_call`: `Ok` with what it returned, or `Err` with the
/// fault caught there.
fn seh_guarded<F: FnOnce() -> R, R>(f: F) -> Result<R, SehFault> {
    struct Ctx<F, R> {
        func: Option<F>,
        result: Option<R>,
    }
    unsafe extern "C" fn trampoline<F: FnOnce() -> R, R>(raw: *mut std::ffi::c_void) {
        // SAFETY: `raw` points to a live `Ctx<F, R>` on `seh_guarded`'s stack.
        let ctx = unsafe { &mut *raw.cast::<Ctx<F, R>>() };
        if let Some(func) = ctx.func.take() {
            ctx.result = Some(func());
        }
    }
    let mut ctx = Ctx { func: Some(f), result: None };
    let mut fault = SehFault::default();
    // SAFETY: `trampoline` runs synchronously inside `larp_seh_call`'s `__try` with a pointer to
    // `ctx`, which outlives the call.
    let ok = unsafe { larp_seh_call(trampoline::<F, R>, (&raw mut ctx).cast(), &raw mut fault, 0) };
    match (ok, ctx.result) {
        (0, _) | (_, None) => Err(fault),
        (_, Some(r)) => Ok(r),
    }
}

/// `create` (a host `Create*PipelineState`), logged first with `LARP_LOG_PIPELINE_COMPILE` and run
/// inside the SEH guard with `LARP_COMPILER_GUARD`: a fault of the driver's compiler (access
/// violation, illegal instruction, a C++ exception escaping it) is logged with `module+offset`,
/// the pipeline's key, blob and shaders, and the pipeline is skipped (`E_FAIL`) instead of the
/// process ending.
fn invoke_create<T>(
    name: &str,
    kind: &str,
    mode: &str,
    create: impl FnOnce() -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    let logging = !matches!(compile_log(), CompileLog::Off);
    if !logging && !compiler_guard_enabled() {
        return create();
    }
    let tid = crate::host::thread_id();
    let key = pipeline_key_now();
    let shaders = label_now();
    if logging {
        flush_compile_line(&format!(
            "pipeline-compile tid={tid} mode={mode} kind={kind} pipeline={key} blob={name} shaders={shaders}"
        ));
    }
    if !compiler_guard_enabled() {
        return create();
    }
    let fault = match seh_guarded(create) {
        Ok(made) => return made,
        Err(fault) => fault,
    };
    let at = locate_fault_address(fault.address as usize);
    let access = if fault.code == 0xC000_0005 {
        let op = match fault.access_kind {
            0 => "read",
            1 => "write",
            _ => "execute",
        };
        format!(" ({op} {:#x})", fault.access_address)
    } else {
        String::new()
    };
    tracing::error!(
        target: "larp_gpu::host",
        tid,
        mode,
        kind,
        pipeline = %key,
        blob = name,
        shaders = %shaders,
        exception = %format_args!("{:#010x}", fault.code),
        at = %at,
        access = %access,
        "host pipeline: driver shader compiler fault caught by LARP_COMPILER_GUARD; skipping pipeline"
    );
    flush_compile_line(&format!(
        "pipeline-compile-CRASH tid={tid} mode={mode} kind={kind} pipeline={key} blob={name} shaders={shaders} code={:#010x} at={at}{access}",
        fault.code
    ));
    set_aside_add(name, kind, fault.code);
    Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

// FAVELA (16/12), item A3 of the vendor profile: the pipelines the driver's compiler faulted on
// (caught by `LARP_COMPILER_GUARD`) are set aside across runs, in `pipelines-set-aside.txt` in the
// pipeline cache's folder of this card and driver (a new driver or card is another folder: it
// makes them again), and passed over before they are made; after a fault, a watcher ends the run
// when a creation has been stuck for 120 s (the driver taken as stuck where the fault left it;
// the next run passes the pipeline over). After the Kelvaroq contributors'
// `kelvaroq-gpu/src/pipeline/guard.rs` (`listed`, `faulted`, `watch`; GPL-3.0-or-later); their
// journal of the pipelines in flight at an abnormal end (suspects made again alone) is not ported.
// `LARP_COMPILER_SET_ASIDE`: `1` on, `0` off; unset, on AMD cards only (UNTESTED there), and only
// where the guard is on.

/// The file of the pipelines set aside, in the pipeline cache's folder of this card and driver.
const SET_ASIDE_FILE: &str = "pipelines-set-aside.txt";

/// How long a creation may run after a fault before the watcher ends the run.
const SET_ASIDE_STUCK_US: u64 = 120_000_000;

/// Pipelines passed over as set aside, this run.
pub(crate) static SET_ASIDE_PASSED: AtomicU64 = AtomicU64::new(0);

/// Whether the set-aside list is kept and honoured (`LARP_COMPILER_SET_ASIDE`, by the vendor profile,
/// with the guard on).
fn set_aside_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = compiler_guard_enabled() && crate::vendor_profile::state(crate::vendor_profile::Lever::CompilerSetAside);
        tracing::info!(
            target: "larp_gpu::host",
            on,
            "pipelines: pipelines the driver's compiler faulted on are set aside across runs, with a 120 s watcher after \
             a fault (LARP_COMPILER_SET_ASIDE: AMD on, UNTESTED on AMD cards; only with LARP_COMPILER_GUARD on)"
        );
        on
    })
}

/// The names in a set-aside file's text: each line's first tab-separated field (`#` lines and
/// empty ones skipped).
fn parse_set_aside(text: &str) -> std::collections::HashSet<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split('\t').next().map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned))
        .collect()
}

/// A set-aside file's line: the pipeline's name, its kind, the fault's code and the time.
fn set_aside_line(name: &str, kind: &str, code: u32, unix: u64) -> String {
    format!("{name}\t{kind}\t{code:#010x}\t{unix}\n")
}

/// The set-aside list: its file (none without a pipeline cache folder: this run only) and names.
fn set_aside_list() -> &'static Mutex<(Option<PathBuf>, std::collections::HashSet<String>)> {
    static LIST: OnceLock<Mutex<(Option<PathBuf>, std::collections::HashSet<String>)>> = OnceLock::new();
    LIST.get_or_init(|| {
        let path = store().and_then(|s| s.entries.as_ref()).map(|d| d.join(SET_ASIDE_FILE));
        let names = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Default::default, |t| parse_set_aside(&t));
        if !names.is_empty() {
            tracing::warn!(
                target: "larp_gpu::host",
                pipelines = names.len(),
                file = ?path,
                "compiler guard: pipelines the driver's compiler faulted on, set aside by earlier runs on this card and \
                 driver, are passed over (their draws or dispatches are dropped; LARP_COMPILER_SET_ASIDE=0 makes them)"
            );
        }
        Mutex::new((path, names))
    })
}

/// `Err` for a pipeline named `name` that is set aside, counted and said once per name.
fn set_aside_passed(name: &str) -> Option<windows::core::Error> {
    if name.is_empty() || !set_aside_on() {
        return None;
    }
    let list = set_aside_list().lock().unwrap_or_else(|e| e.into_inner());
    if !list.1.contains(name) {
        return None;
    }
    SET_ASIDE_PASSED.fetch_add(1, Relaxed);
    static SAID: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(name.to_owned()) {
        tracing::warn!(target: "larp_gpu::host", pipeline = name, file = ?list.0, "pipeline set aside for this card and driver: passed over");
    }
    Some(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

/// Sets aside the pipeline named `name` (of `kind`), whose creation faulted with `code`, and starts
/// the watcher.
fn set_aside_add(name: &str, kind: &str, code: u32) {
    if name.is_empty() || !set_aside_on() {
        return;
    }
    let written = {
        let mut list = set_aside_list().lock().unwrap_or_else(|e| e.into_inner());
        list.1.insert(name.to_owned());
        list.0.clone().map(|path| {
            use std::io::Write;
            let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut f| f.write_all(set_aside_line(name, kind, code, unix).as_bytes()))
                .map(|()| path)
        })
    };
    tracing::warn!(
        target: "larp_gpu::host",
        pipeline = name,
        kind,
        file = ?written,
        "compiler guard: pipeline set aside for this card and driver; no later run on them makes it again"
    );
    set_aside_watch();
}

/// After a fault: a thread that ends the run if a creation has run for [`SET_ASIDE_STUCK_US`].
fn set_aside_watch() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let spawned = std::thread::Builder::new().name("larp-compiler-guard".into()).spawn(|| {
            loop {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let now = crate::host::now_us();
                let longest = CALLS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .iter()
                    .map(|c| (now.saturating_sub(c.3), c.2.clone()))
                    .max_by_key(|c| c.0);
                if let Some((us, what)) = longest
                    && us >= SET_ASIDE_STUCK_US
                {
                    crate::host::fail(format_args!(
                        "pipelines: the creation of {what} has run for {} s since the driver's compiler faulted \
                         (LARP_COMPILER_SET_ASIDE): the driver is taken as stuck where the fault left it; the \
                         pipeline that faulted is set aside, the next run passes over it",
                        us / 1_000_000
                    ));
                }
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "compiler guard: no watcher for a driver stuck after a fault");
        }
    });
}

/// A creation of this thread, listed in [`CALLS`] until dropped.
struct Call(u32, u64, #[allow(dead_code)] larp_tracy::Zone);

fn call(what: &'static str, name: &str) -> Call {
    let (thread, since) = (crate::host::thread_id(), crate::host::now_us());
    let label = LABEL.with(|l| l.borrow().clone());
    let zone = larp_tracy::Zone::at(match what {
        "load" => larp_tracy::location!("pipeline: load"),
        _ => larp_tracy::location!("pipeline: create"),
    });
    zone.text(format_args!("{label}"));
    CALLS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((thread, what, format!("{name} {label}"), since));
    Call(thread, since, zone)
}

impl Drop for Call {
    fn drop(&mut self) {
        CALLS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|c| (c.0, c.3) != (self.0, self.1));
    }
}

/// For the report when the host device is removed: the pipeline creations
/// running at that moment.
pub(crate) fn removal_note() -> String {
    use std::fmt::Write;
    let now = crate::host::now_us();
    let mut text = String::from("pipelines: ");
    let calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    if calls.is_empty() {
        text.push_str("no creation running");
    }
    for (i, (thread, what, name, since)) in calls.iter().enumerate() {
        let _ = write!(
            text,
            "{}{what} of {name} running for {:.1} ms on thread {thread}",
            if i == 0 { "" } else { ", " },
            now.saturating_sub(*since) as f64 / 1000.0
        );
    }
    text
}

/// The folder of this card's and driver's entries, if they are kept on disk.
pub(crate) fn entries() -> Option<&'static Path> {
    store()?.entries.as_deref()
}

/// A pipeline's name on disk: the hash of what its host
/// description holds. `root`: its root signature, with the places of its
/// static samplers (`super::samplers`); empty if one is not known: no name,
/// and no entry ([`pipeline`]).
pub(crate) fn name(kind: &str, root: &[u8], code: &[&[u8]], state: &str) -> String {
    if root.is_empty() {
        return String::new();
    }
    let mut h = blake3::Hasher::new();
    for part in [kind.as_bytes(), root].into_iter().chain(code.iter().copied()).chain([state.as_bytes()]) {
        h.update(&(part.len() as u64).to_le_bytes());
        h.update(part);
    }
    h.finalize().to_hex()[..32].to_owned()
}

/// The entry's file for the pipeline named `name` ([`name`], 32 hex
/// digits).
fn path_of(dir: &Path, name: &str) -> PathBuf {
    let split = name.len().min(2);
    dir.join(&name[..split]).join(&name[split..])
}

/// An entry's header: [`TAG`], the blob's length (u64, little-endian) and
/// the first 16 bytes of its blake3 hash; the blob follows.
const TAG: &[u8; 8] = b"VICBLOB1";
const HEADER: usize = 8 + 8 + 16;

fn header(blob: &[u8]) -> [u8; HEADER] {
    let mut header = [0u8; HEADER];
    header[..8].copy_from_slice(TAG);
    header[8..16].copy_from_slice(&(blob.len() as u64).to_le_bytes());
    header[16..].copy_from_slice(&blake3::hash(blob).as_bytes()[..16]);
    header
}

thread_local! {
    /// This thread makes a pipeline only for its blob ([`unless_on_disk`]),
    /// and whether [`pipeline`] passed one over because it had one.
    static WARMING: std::cell::Cell<(bool, bool)> = const { std::cell::Cell::new((false, false)) };
}

/// `make`'s result and whether it was passed over: with `warming`, a
/// graphics or mesh pipeline [`pipeline`] is asked for on this thread
/// meanwhile is not created if its entry is on disk or queued for the
/// writer ([`Store::on_disk`]); `make` then sees the creation fail, and says
/// nothing of it ([`passed_over`]). For a pipeline made at the menu for
/// its blob alone (`super::make`): at a start after the first, every one.
pub(crate) fn unless_on_disk<T>(warming: bool, make: impl FnOnce() -> T) -> (T, bool) {
    WARMING.set((warming, false));
    let made = make();
    let (_, passed) = WARMING.replace((false, false));
    (made, passed)
}

/// Whether [`pipeline`] passed over the creation it was last asked for on
/// this thread ([`unless_on_disk`]): not a failure, and not to be tried
/// another way.
pub(crate) fn passed_over() -> bool {
    WARMING.get().1
}

/// A cached blob, kept in the storage it was found in until the driver's
/// creation call returns: a disk entry is the file's own buffer (header
/// included, the payload borrowed past it), not a copy of its payload.
/// From skuza-oss/vodka #1321 (borxR), GPL-3.0.
enum CachedBlob {
    /// A whole disk entry, checked by [`whole_entry`].
    Disk(Vec<u8>),
    /// A blob still in the writer's queue.
    Pending(Arc<[u8]>),
}

impl CachedBlob {
    fn from_disk(entry: Vec<u8>) -> Option<Self> {
        whole_entry(&entry).then_some(Self::Disk(entry))
    }

    /// The driver's bytes.
    fn payload(&self) -> &[u8] {
        match self {
            Self::Disk(entry) => &entry[HEADER..],
            Self::Pending(blob) => blob,
        }
    }
}

/// Whether `bytes` is a whole entry: [`TAG`], the length of what follows the
/// header and its hash, and a blob of at least one byte.
fn whole_entry(bytes: &[u8]) -> bool {
    bytes.len() > HEADER
        && &bytes[..8] == TAG
        && u64::from_le_bytes(bytes[8..16].try_into().unwrap_or_default()) == (bytes.len() - HEADER) as u64
        && bytes[16..HEADER] == blake3::hash(&bytes[HEADER..]).as_bytes()[..16]
}

/// What [`read`] found for a pipeline.
enum Found {
    /// The host's blob.
    Blob(CachedBlob),
    /// No entry.
    Absent,
    /// An entry that is short, of another tag or whose hash does not match.
    Damaged,
}

/// The entry named `name`: still in the writer's queue, or on disk.
fn read(store: &Store, name: &str) -> Found {
    if let Some(blob) = store.pending.lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        return Found::Blob(CachedBlob::Pending(blob.clone()));
    }
    let Some(dir) = &store.entries else { return Found::Absent };
    let _zone = larp_tracy::zone!("pipeline blob: read");
    let began = Instant::now();
    let bytes = std::fs::read(path_of(dir, name));
    let found = match bytes {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Found::Absent,
        Err(_) => Found::Damaged,
        Ok(bytes) => CachedBlob::from_disk(bytes).map_or(Found::Damaged, Found::Blob),
    };
    COUNTS.read.add(began.elapsed());
    found
}

/// A time measured many times: how many, the total and the longest, in
/// microseconds.
struct Timed([AtomicU64; 3]);

impl Timed {
    const fn new() -> Timed {
        Timed([const { AtomicU64::new(0) }; 3])
    }

    fn add(&self, took: Duration) {
        let us = took.as_micros() as u64;
        self.0[0].fetch_add(1, Relaxed);
        self.0[1].fetch_add(us, Relaxed);
        self.0[2].fetch_max(us, Relaxed);
    }

    fn n(&self) -> u64 {
        self.0[0].load(Relaxed)
    }

    /// "<n> in <total> ms, longest <longest> ms".
    fn text(&self) -> String {
        let ms = |i: usize| self.0[i].load(Relaxed) as f64 / 1e3;
        format!("{} in {:.1} ms, longest {:.1} ms", self.n(), ms(1), ms(2))
    }
}

/// FAVELA (30/12): as cargas do disco com o jogo já aberto (ler o arquivo e criar a pipeline com ele),
/// para a linha das atrasadas ([`super::make::say_late`]). As da abertura não entram.
static LOADS_IN_PLAY: Timed = Timed::new();

/// Soma uma carga em `to` se ela veio de um arquivo (e não da fila de gravação) e o jogo já abriu.
fn note_load(to: &Timed, blob: &CachedBlob, in_play: bool, took: Duration) {
    if in_play && matches!(blob, CachedBlob::Disk(_)) {
        to.add(took);
    }
}

/// [`LOADS_IN_PLAY`]: quantas, a soma e a mais longa, em milissegundos.
pub(crate) fn loads_in_play() -> (u64, f64, f64) {
    let ms = |i: usize| LOADS_IN_PLAY.0[i].load(Relaxed) as f64 / 1e3;
    (LOADS_IN_PLAY.n(), ms(1), ms(2))
}

/// The kinds of pipeline [`pipeline`] is given.
const KINDS: [&str; 3] = ["compute", "graphics", "mesh"];

struct Counts {
    /// Pipelines whose entry was not on disk, was damaged, or was refused
    /// by the host (and created without it).
    absent: AtomicU64,
    damaged: AtomicU64,
    /// Entries written, and their bytes (header included); writes that
    /// failed; `GetCachedBlob` calls that failed.
    written: AtomicU64,
    written_bytes: AtomicU64,
    write_failed: AtomicU64,
    blob_failed: AtomicU64,
    /// Entries in the writer's queue now, and the most at once.
    queue: AtomicU64,
    queue_peak: AtomicU64,
    /// Creations that waited for room under the queue's cap.
    queue_waits: AtomicU64,
    write: Timed,
    get_blob: Timed,
    read: Timed,
    /// Creation by kind ([`KINDS`]): with a blob (accepted), and without.
    with_blob: [Timed; 3],
    without: [Timed; 3],
    /// The bytes of the blobs pipelines were created with, by kind: what a
    /// pipeline kept alive holds on the host's side is about its blob.
    blob_bytes: [AtomicU64; 3],
}

static COUNTS: Counts = Counts {
    absent: AtomicU64::new(0),
    damaged: AtomicU64::new(0),
    written: AtomicU64::new(0),
    written_bytes: AtomicU64::new(0),
    write_failed: AtomicU64::new(0),
    blob_failed: AtomicU64::new(0),
    queue: AtomicU64::new(0),
    queue_peak: AtomicU64::new(0),
    queue_waits: AtomicU64::new(0),
    write: Timed::new(),
    get_blob: Timed::new(),
    read: Timed::new(),
    with_blob: [const { Timed::new() }; 3],
    without: [const { Timed::new() }; 3],
    blob_bytes: [const { AtomicU64::new(0) }; 3],
};

/// Blobs the host refused at creation, by result code.
static REFUSED: Mutex<BTreeMap<i32, u64>> = Mutex::new(BTreeMap::new());

/// Pipelines not created because their entry was there ([`unless_on_disk`]).
pub(crate) static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

/// The pipeline named `name`, of `kind`: by `create` with its cached blob
/// if there is one, else (or if the host refuses it) by `create(None)`,
/// its blob then queued for the writer. Returned at once in every case.
/// One with no name is created, and no entry read or kept.
pub(crate) fn pipeline(
    name: &str,
    kind: &str,
    create: impl Fn(Option<&[u8]>) -> windows::core::Result<ID3D12PipelineState>,
) -> windows::core::Result<ID3D12PipelineState> {
    pipeline_in(store().filter(|_| !name.is_empty()), name, kind, create, cached_blob)
}

fn pipeline_in<T>(
    store: Option<&Store>,
    name: &str,
    kind: &str,
    create: impl Fn(Option<&[u8]>) -> windows::core::Result<T>,
    cached_blob: impl FnOnce(&T) -> windows::core::Result<Arc<[u8]>>,
) -> windows::core::Result<T> {
    if WARMING.get().0 && kind != "compute" && store.is_some_and(|store| store.on_disk(name)) {
        WARMING.set((true, true));
        PASSED_OVER.fetch_add(1, Relaxed);
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_ABORT));
    }
    // A pipeline the driver's compiler faulted on in an earlier run on this card and driver
    // (`LARP_COMPILER_SET_ASIDE`): passed over.
    if let Some(e) = set_aside_passed(name) {
        return Err(e);
    }
    let kind_name = kind;
    let kind = KINDS.iter().position(|&k| k == kind).unwrap_or(KINDS.len() - 1);
    let began = Instant::now();
    let (found, replace) = match store.map_or(Found::Absent, |store| read(store, name)) {
        Found::Blob(blob) => {
            let payload = blob.payload();
            let created = Instant::now();
            let made = {
                let _call = call("load", name);
                invoke_create(name, kind_name, "load", || create(Some(payload)))
            };
            match made {
                Ok(pso) => {
                    COUNTS.with_blob[kind].add(created.elapsed());
                    note_load(&LOADS_IN_PLAY, &blob, super::make::in_play(), began.elapsed());
                    COUNTS.blob_bytes[kind].fetch_add(payload.len() as u64, Relaxed);
                    LOADED.fetch_add(1, Relaxed);
                    crate::host::trail(|| {
                        format!(
                            "pipeline blobs: created {} from its blob in {:.1} ms",
                            label_now(),
                            began.elapsed().as_secs_f64() * 1e3
                        )
                    });
                    return Ok(pso);
                }
                Err(e) => {
                    let first = {
                        let mut refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
                        let first = refused.is_empty();
                        *refused.entry(e.code().0).or_default() += 1;
                        first
                    };
                    if first {
                        tracing::debug!(
                            error = %e,
                            "pipeline blobs: the host refused a cached blob (another driver, adapter or vkd3d-proton \
                             build, or a damaged blob), the pipeline is made without it and its entry replaced; the \
                             counts line has them by code"
                        );
                    }
                    (format!("its blob refused: {e}"), true)
                }
            }
        }
        Found::Absent => {
            COUNTS.absent.fetch_add(1, Relaxed);
            ("no blob".to_owned(), false)
        }
        Found::Damaged => {
            COUNTS.damaged.fetch_add(1, Relaxed);
            ("its blob damaged".to_owned(), true)
        }
    };
    let created = Instant::now();
    let pso = {
        let _call = call("make", name);
        invoke_create(name, kind_name, "make", || create(None))?
    };
    COUNTS.without[kind].add(created.elapsed());
    MADE.fetch_add(1, Relaxed);
    crate::host::trail(|| {
        format!(
            "pipeline blobs: made {} in {:.1} ms ({found})",
            label_now(),
            began.elapsed().as_secs_f64() * 1e3
        )
    });
    let Some(store) = store else { return Ok(pso) };
    let asked = Instant::now();
    let getting = larp_tracy::zone!("pipeline blob: get from the host");
    let blob = cached_blob(&pso);
    drop(getting);
    COUNTS.get_blob.add(asked.elapsed());
    match blob {
        Ok(blob) if !blob.is_empty() => keep(store, name, blob, replace),
        Ok(_) => {
            COUNTS.blob_failed.fetch_add(1, Relaxed);
        }
        Err(e) => {
            if COUNTS.blob_failed.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(error = %e, "pipeline blobs: the host gave none for a pipeline, it is compiled again by the next run");
            }
        }
    }
    Ok(pso)
}

fn cached_blob(pso: &ID3D12PipelineState) -> windows::core::Result<Arc<[u8]>> {
    // SAFETY: a live pipeline; the blob is copied out before it is released.
    let blob = unsafe { pso.GetCachedBlob()? };
    let size = unsafe { blob.GetBufferSize() };
    if size == 0 {
        return Ok(Arc::from([]));
    }
    // SAFETY: the nonempty blob owns these bytes until it is released.
    let bytes = unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), size) };
    Ok(Arc::from(bytes))
}

/// What the writer is given.
enum Job {
    /// An entry: written unless one is there already, or over it
    /// (`replace`: the one there was refused or damaged); the index has it
    /// once it is.
    Entry { dir: PathBuf, pending: Arc<Pending>, name: String, blob: Arc<[u8]>, replace: bool, index: Option<Arc<Index>> },
    /// The list of the title's creations, and the counts' line after it.
    Created,
}

/// Publishes the blob for this process and, when scoped, for later runs:
/// when the writers' queue is at its cap ([`pending_cap`]), after they have
/// written enough of it.
fn keep(store: &Store, name: &str, blob: Arc<[u8]>, replace: bool) {
    let Some(dir) = &store.entries else {
        store.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(name.to_owned(), blob);
        return;
    };
    let bytes = blob.len() as u64;
    // (Before the queue's lock, which the writers take to finish a job.)
    if GATE.admit(bytes, pending_cap(), GATE_LONGEST) {
        COUNTS.queue_waits.fetch_add(1, Relaxed);
    }
    let mut pending = store.pending.lock().unwrap_or_else(|e| e.into_inner());
    pending.insert(name.to_owned(), blob.clone());
    COUNTS.queue_peak.fetch_max(COUNTS.queue.fetch_add(1, Relaxed) + 1, Relaxed);
    if !send(Job::Entry {
        dir: dir.clone(),
        pending: store.pending.clone(),
        name: name.to_owned(),
        blob,
        replace,
        index: store.index.clone(),
    }) {
        pending.remove(name);
        COUNTS.queue.fetch_sub(1, Relaxed);
        GATE.release(bytes);
    }
}

/// The entries given to the writer and not written yet.
pub(crate) fn queued_writes() -> u64 {
    COUNTS.queue.load(Relaxed)
}

/// The bytes of the blobs queued for the writers now.
pub(crate) fn queued_write_bytes() -> u64 {
    GATE.bytes()
}

/// Removes a completed job's blob if a later job has not replaced it.
fn forget(pending: &Pending, name: &str, blob: &Arc<[u8]>) {
    {
        let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.get(name).is_some_and(|entry| Arc::ptr_eq(entry, blob)) {
            pending.remove(name);
        }
        COUNTS.queue.fetch_sub(1, Relaxed);
    }
    GATE.release(blob.len() as u64);
}

/// The bytes queued for the writers, and a wait for room under their cap.
struct Gate {
    bytes: Mutex<u64>,
    freed: Condvar,
}

/// The longest one creation waits for room under the cap: past it, it
/// queues all the same (a writer that stopped never holds the title).
const GATE_LONGEST: Duration = Duration::from_secs(10);

static GATE: Gate = Gate::new();

impl Gate {
    const fn new() -> Gate {
        Gate { bytes: Mutex::new(0), freed: Condvar::new() }
    }

    /// Counts `n` more bytes once they fit under `cap` (none: no cap; one
    /// blob alone always fits), waiting at most `longest` for the writers
    /// to make room. Whether it waited.
    fn admit(&self, n: u64, cap: Option<u64>, longest: Duration) -> bool {
        let mut bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
        let mut waited = false;
        if let Some(cap) = cap {
            let began = Instant::now();
            while *bytes != 0 && bytes.saturating_add(n) > cap {
                let Some(left) = longest.checked_sub(began.elapsed()) else {
                    static SAID: std::sync::Once = std::sync::Once::new();
                    let queued_mb = *bytes >> 20;
                    SAID.call_once(|| {
                        tracing::warn!(queued_mb, cap_mb = cap >> 20, "pipeline blobs: the writers made no room in time, a blob is queued over the cap")
                    });
                    break;
                };
                waited = true;
                bytes = self.freed.wait_timeout(bytes, left).unwrap_or_else(|e| e.into_inner()).0;
            }
        }
        *bytes = bytes.saturating_add(n);
        waited
    }

    /// `n` bytes were written (or not queued): room for those waiting.
    fn release(&self, n: u64) {
        let mut bytes = self.bytes.lock().unwrap_or_else(|e| e.into_inner());
        *bytes = bytes.saturating_sub(n);
        drop(bytes);
        self.freed.notify_all();
    }

    fn bytes(&self) -> u64 {
        *self.bytes.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The cap of the bytes queued for the writers, from the installed RAM
/// `total` (0: not known) and `LARP_BLOB_QUEUE_MB` (`value`): 256 MiB with
/// 16 GiB or less, 512 MiB up to 32 GiB, 1 GiB above; a number of MiB in
/// its place; `0` or `off`: none, as before.
fn cap_for(total: u64, value: Option<&str>) -> Option<u64> {
    const GIB: u64 = 1 << 30;
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "no") => return None,
        Some(v) if !v.is_empty() && v != "auto" => {
            if let Ok(mb) = v.parse::<u64>() {
                return Some(mb.max(1) << 20);
            }
        }
        _ => {}
    }
    // (A machine of 16 GB says a little less: up to 16.5 GiB is 16.)
    Some(match total {
        t if t <= 16 * GIB + GIB / 2 => 256 << 20,
        t if t <= 32 * GIB + GIB / 2 => 512 << 20,
        _ => 1 << 30,
    })
}

/// The cap in effect ([`cap_for`]).
fn pending_cap() -> Option<u64> {
    static CAP: OnceLock<Option<u64>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let cap = cap_for(total_ram(), std::env::var("LARP_BLOB_QUEUE_MB").ok().as_deref());
        tracing::info!(cap_mb = cap.map_or(0, |c| c >> 20), "pipeline blobs: the writers' queue has a cap (LARP_BLOB_QUEUE_MB; 0: none)");
        cap
    })
}

/// Installed physical RAM in bytes, 0 if not known.
fn total_ram() -> u64 {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: a plain structure of integers, its length set before the call.
    let mut mem = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..unsafe { std::mem::zeroed() } };
    // SAFETY: `dwLength` is the structure's size.
    if unsafe { GlobalMemoryStatusEx(&mut mem) } != 0 { mem.ullTotalPhys } else { 0 }
}

/// How many writers, from the logical processors and `LARP_BLOB_WRITERS`
/// (`value`): two with eight or more, else one; a number (1 to 8) in its
/// place.
fn writers_for(logical: usize, value: Option<&str>) -> usize {
    match value.map(str::trim).and_then(|v| v.parse::<usize>().ok()) {
        Some(n) if n >= 1 => n.min(8),
        _ => {
            if logical >= 8 {
                2
            } else {
                1
            }
        }
    }
}

/// Sends `job` to the writer, started on first use; whether it went.
fn send(job: Job) -> bool {
    static WRITER: OnceLock<Option<Mutex<Sender<Job>>>> = OnceLock::new();
    let writer = WRITER.get_or_init(|| {
        let (sender, jobs) = channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        let logical = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let writers = writers_for(logical, std::env::var("LARP_BLOB_WRITERS").ok().as_deref());
        let mut started = 0;
        for i in 0..writers {
            let jobs = jobs.clone();
            let spawned = std::thread::Builder::new().name(format!("larp-pipeline-blobs-{i}")).spawn(move || {
                // Below the title's threads and ours that it waits for.
                // SAFETY: a plain call on our own thread.
                unsafe {
                    use windows::Win32::System::Threading::*;
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
                }
                loop {
                    // (One writer waits for the next job at a time.)
                    let job = jobs.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(job) = job else { break };
                    match job {
                        Job::Entry { dir, pending, name, blob, replace, index } => {
                            write(&dir, &name, &blob, replace, index.as_deref());
                            forget(&pending, &name, &blob);
                        }
                        Job::Created => {
                            save_created();
                            say("a save of the list");
                        }
                    }
                }
            });
            match spawned {
                Ok(_) => started += 1,
                Err(e) => tracing::warn!(error = %e, "pipeline blobs: a writer thread was not started"),
            }
        }
        if started == 0 {
            tracing::warn!("pipeline blobs: no thread to write them, pipelines are not kept");
            return None;
        }
        tracing::debug!(writers = started, logical, "pipeline blobs: writer threads (LARP_BLOB_WRITERS)");
        Some(Mutex::new(sender))
    });
    writer
        .as_ref()
        .is_some_and(|sender| sender.lock().unwrap_or_else(|e| e.into_inner()).send(job).is_ok())
}

/// Writes the entry named `name` (a writer's thread): to a temporary
/// name beside it (its own, for two writers), renamed over it when whole;
/// `index` has it then.
fn write(dir: &Path, name: &str, blob: &[u8], replace: bool, index: Option<&Index>) {
    let _zone = larp_tracy::zone!("pipeline blob: write");
    let path = path_of(dir, name);
    if !replace && path.is_file() {
        if let Some(index) = index {
            index.insert(name);
        }
        return;
    }
    let began = Instant::now();
    static TMP: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!("{}.{}.tmp", std::process::id(), TMP.fetch_add(1, Relaxed)));
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(&header(blob))?;
            file.write_all(blob)
        })
        .and_then(|()| std::fs::rename(&tmp, &path));
    COUNTS.write.add(began.elapsed());
    match written {
        Ok(()) => {
            COUNTS.written.fetch_add(1, Relaxed);
            COUNTS.written_bytes.fetch_add((HEADER + blob.len()) as u64, Relaxed);
            if let Some(index) = index {
                index.insert(name);
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            if COUNTS.write_failed.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(error = %e, path = %path.display(), "pipeline blobs: an entry was not written");
            }
        }
    }
}

/// Called once a second by the host's sweep: at most
/// every 20 s, when the title created pipelines the list lacks or
/// entries were written since the last time, the writer appends to the
/// list and says the counts.
pub(crate) fn save_soon() {
    save_soon_every(20_000);
}

/// [`save_soon`] without its 20 s: the opening's progress asks it at its
/// own moments, at most every 4 s (`crate::prep::SaveSoon`), not only by
/// the host's sweep (M3a.5).
pub(crate) fn save_soon_now() {
    save_soon_every(0);
}

/// [`save_soon`], at most once each `gap_ms` (the two share the last time).
fn save_soon_every(gap_ms: u64) {
    static LAST: AtomicU64 = AtomicU64::new(0);
    static WRITTEN: AtomicU64 = AtomicU64::new(0);
    let now = crate::host::now_ms();
    if now < LAST.load(Relaxed) + gap_ms {
        return;
    }
    let written = COUNTS.written.load(Relaxed);
    if !super::created::waiting() && WRITTEN.load(Relaxed) == written {
        return;
    }
    LAST.store(now, Relaxed);
    WRITTEN.store(written, Relaxed);
    send(Job::Created);
}

/// At the end (`end_title`): waits up to 2 s for the
/// writer's queue to be written, then says the counts.
pub(crate) fn end() {
    let began = Instant::now();
    while COUNTS.queue.load(Relaxed) > 0 && began.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    say("the end");
    // The late ones of this run, and their ledger for the next opening.
    super::make::say_late("the end");
}

/// The mean milliseconds of a creation with its blob and of one without,
/// since the start (for the opening's lines of proof).
pub(crate) fn create_ms_avg() -> (f64, f64) {
    let avg = |timed: &[Timed; 3]| {
        let (n, us) = timed.iter().fold((0u64, 0u64), |(n, us), t| (n + t.0[0].load(Relaxed), us + t.0[1].load(Relaxed)));
        if n == 0 { 0.0 } else { us as f64 / n as f64 / 1e3 }
    };
    (avg(&COUNTS.with_blob), avg(&COUNTS.without))
}

/// The counts' line, said `at` a save of the list, the end, or the
/// diagnostics report.
fn say(at: &str) {
    let refused = {
        let refused = REFUSED.lock().unwrap_or_else(|e| e.into_inner());
        let n: u64 = refused.values().sum();
        let codes: Vec<String> = refused.iter().map(|(code, n)| format!("{n} with {:#x}", *code as u32)).collect();
        if codes.is_empty() { "0".to_owned() } else { format!("{n} ({})", codes.join(", ")) }
    };
    let by_kind = |timed: &[Timed; 3]| {
        KINDS.iter().zip(timed).map(|(kind, t)| format!("{kind} {}", t.text())).collect::<Vec<_>>().join("; ")
    };
    let blob_mb = KINDS
        .iter()
        .zip(&COUNTS.blob_bytes)
        .map(|(kind, b)| format!("{kind} {:.0}", b.load(Relaxed) as f64 / 1e6))
        .collect::<Vec<_>>()
        .join("; ");
    let loaded: u64 = COUNTS.with_blob.iter().map(Timed::n).sum();
    let made: u64 = COUNTS.without.iter().map(Timed::n).sum();
    tracing::debug!(
        at,
        loaded_with_blob = loaded,
        made_without = made,
        no_entry = COUNTS.absent.load(Relaxed),
        damaged = COUNTS.damaged.load(Relaxed),
        refused = %refused,
        written = COUNTS.written.load(Relaxed),
        written_mb = format_args!("{:.1}", COUNTS.written_bytes.load(Relaxed) as f64 / 1e6),
        write_failed = COUNTS.write_failed.load(Relaxed),
        no_blob_from_host = COUNTS.blob_failed.load(Relaxed),
        queue_now = COUNTS.queue.load(Relaxed),
        queue_peak = COUNTS.queue_peak.load(Relaxed),
        queued_mb = format_args!("{:.1}", queued_write_bytes() as f64 / 1e6),
        waited_for_room = COUNTS.queue_waits.load(Relaxed),
        writes = %COUNTS.write.text(),
        get_cached_blob = %COUNTS.get_blob.text(),
        reads = %COUNTS.read.text(),
        create_with_blob = %by_kind(&COUNTS.with_blob),
        create_without = %by_kind(&COUNTS.without),
        blob_mb = %blob_mb,
        "pipeline blobs since the start: pipelines created with their blob and made without one (no entry \
         on disk, a damaged entry, or a blob the host refused, by result code), entries written by the writer \
         thread and their MB, its queue now and at most, and the times: writes, GetCachedBlob, reads, creation \
         with a blob and without by kind, and the MB of the blobs created with by kind"
    );
}

/// The diagnostics report's line (`copystat`).
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    say("the diagnostics report");
}

/// `LARP_BLOB_INDEX`: whether an entry is on disk is told by the index
/// ([`Index`]) once it is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndexMode {
    /// A look at the disk for each (the default until proved).
    Off,
    On,
    /// Both, and the log says when they disagree (the disk's answer is taken).
    Verify,
}

fn parse_index_mode(value: Option<&str>) -> IndexMode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("1" | "on" | "yes") => IndexMode::On,
        Some("verify") => IndexMode::Verify,
        _ => IndexMode::Off,
    }
}

fn index_mode() -> IndexMode {
    static MODE: OnceLock<IndexMode> = OnceLock::new();
    *MODE.get_or_init(|| parse_index_mode(std::env::var("LARP_BLOB_INDEX").ok().as_deref()))
}

/// Times the index and the disk disagreed (`LARP_BLOB_INDEX=verify`).
static INDEX_DISAGREED: AtomicU64 = AtomicU64::new(0);

/// The names of the entries on disk (whole ones: longer than the header),
/// read once at the start from the 256 folders of a scope, eight at a
/// time, then kept with each entry written; asked instead of the disk once
/// it is read.
struct Index {
    names: Mutex<HashSet<[u8; 16]>>,
    ready: AtomicBool,
}

/// An entry's name ([`name`], 32 hex digits) as 16 bytes.
fn key(name: &str) -> Option<[u8; 16]> {
    let bytes = name.as_bytes();
    if bytes.len() != 32 {
        return None;
    }
    let digit = |c: u8| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    };
    let mut key = [0u8; 16];
    for (i, pair) in bytes.chunks_exact(2).enumerate() {
        key[i] = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(key)
}

impl Index {
    fn new() -> Index {
        Index { names: Mutex::new(HashSet::new()), ready: AtomicBool::new(false) }
    }

    /// Reads `dir`'s entries on a thread of its own.
    fn start(index: &Arc<Index>, dir: PathBuf) {
        let index = index.clone();
        let spawned = std::thread::Builder::new().name("larp-pipeline-blobs-index".into()).spawn(move || {
            // SAFETY: a plain call on our own thread.
            unsafe {
                use windows::Win32::System::Threading::*;
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            let began = Instant::now();
            let entries = index.fill(&dir);
            tracing::info!(entries, ms = began.elapsed().as_millis() as u64, "blobs: index ready");
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "pipeline blobs: no thread for the index, the disk is asked for each entry");
        }
    }

    /// Reads `dir`'s entries into the index, which is ready from then;
    /// how many it has.
    fn fill(&self, dir: &Path) -> usize {
        const FOLDERS: usize = 256;
        const AT_ONCE: usize = 8;
        let found: Vec<[u8; 16]> = std::thread::scope(|scope| {
            let parts: Vec<_> = (0..AT_ONCE)
                .map(|part| {
                    scope.spawn(move || {
                        let mut found = Vec::new();
                        for folder in (part..FOLDERS).step_by(AT_ONCE) {
                            list_folder(dir, folder as u8, &mut found);
                        }
                        found
                    })
                })
                .collect();
            parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
        });
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        names.extend(found);
        self.ready.store(true, std::sync::atomic::Ordering::Release);
        names.len()
    }

    /// Whether the entry named `name` is on disk; none until the index is read.
    fn contains(&self, name: &str) -> Option<bool> {
        if !self.ready.load(std::sync::atomic::Ordering::Acquire) {
            return None;
        }
        let key = key(name)?;
        Some(self.names.lock().unwrap_or_else(|e| e.into_inner()).contains(&key))
    }

    /// The entry named `name` is on disk now.
    fn insert(&self, name: &str) {
        if let Some(key) = key(name) {
            self.names.lock().unwrap_or_else(|e| e.into_inner()).insert(key);
        }
    }
}

/// The whole entries in `dir`'s folder of the names starting with
/// `folder` (two hex digits), into `found`.
fn list_folder(dir: &Path, folder: u8, found: &mut Vec<[u8; 16]>) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW,
        FindNextFileW, WIN32_FIND_DATAW,
    };
    let prefix = format!("{folder:02x}");
    let pattern: Vec<u16> = dir.join(&prefix).join("*").as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: a plain structure of integers.
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    // SAFETY: a pattern ending in a zero and our structure; the search is closed below.
    let find = unsafe {
        FindFirstFileExW(
            pattern.as_ptr(),
            FindExInfoBasic,
            (&raw mut data).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if find == INVALID_HANDLE_VALUE || find.is_null() {
        return;
    }
    loop {
        let size = (u64::from(data.nFileSizeHigh) << 32) | u64::from(data.nFileSizeLow);
        if data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 && size > HEADER as u64 {
            let len = data.cFileName.iter().position(|&c| c == 0).unwrap_or(data.cFileName.len());
            let rest = String::from_utf16_lossy(&data.cFileName[..len]);
            // A temporary (`<rest>.<pid>.<n>.tmp`) or another file is no entry.
            if let Some(key) = key(&format!("{prefix}{rest}")) {
                found.push(key);
            }
        }
        // SAFETY: the open search and our structure.
        if unsafe { FindNextFileW(find, &mut data) } == 0 {
            break;
        }
    }
    // SAFETY: the search opened above, closed once.
    unsafe { FindClose(find) };
}

#[cfg(test)]
mod queue_tests {
    use super::*;

    #[test]
    fn writer_backpressure_blocks_over_cap_and_resumes_after_forget() {
        let gate = Arc::new(Gate::new());
        let long = Duration::from_secs(30);
        // Under the cap: no wait.
        assert!(!gate.admit(60, Some(100), long));
        assert_eq!(gate.bytes(), 60);
        // One more over it waits until the writers forget the first.
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let waiter = {
            let gate = gate.clone();
            std::thread::spawn(move || {
                let waited = gate.admit(60, Some(100), long);
                done_tx.send(waited).unwrap();
            })
        };
        assert!(done_rx.recv_timeout(Duration::from_millis(300)).is_err(), "it waits while the queue is full");
        assert_eq!(gate.bytes(), 60);
        gate.release(60);
        assert_eq!(done_rx.recv_timeout(Duration::from_secs(5)), Ok(true));
        waiter.join().unwrap();
        assert_eq!(gate.bytes(), 60);
        // A blob larger than the cap alone goes when the queue is empty.
        gate.release(60);
        assert!(!gate.admit(500, Some(100), long));
        gate.release(500);
        // No cap: never waits.
        assert!(!gate.admit(u64::MAX / 4, None, long));
        assert!(!gate.admit(u64::MAX / 4, None, long));
        gate.release(u64::MAX);
        assert_eq!(gate.bytes(), 0);
        // A writer that never makes room holds a creation at most so long.
        assert!(!gate.admit(90, Some(100), long));
        let began = Instant::now();
        assert!(gate.admit(90, Some(100), Duration::from_millis(100)));
        assert!(began.elapsed() < Duration::from_secs(5));
        assert_eq!(gate.bytes(), 180);
    }

    #[test]
    fn writers_two_from_eight_logical() {
        assert_eq!(writers_for(4, None), 1);
        assert_eq!(writers_for(7, None), 1);
        assert_eq!(writers_for(8, None), 2);
        assert_eq!(writers_for(32, None), 2);
        assert_eq!(writers_for(32, Some("1")), 1);
        assert_eq!(writers_for(4, Some(" 3 ")), 3);
        assert_eq!(writers_for(4, Some("99")), 8);
        assert_eq!(writers_for(16, Some("0")), 2);
        assert_eq!(writers_for(16, Some("auto")), 2);
        // The cap by RAM.
        const GIB: u64 = 1 << 30;
        assert_eq!(cap_for(16 * GIB - GIB / 4, None), Some(256 << 20));
        assert_eq!(cap_for(16 * GIB, Some("auto")), Some(256 << 20));
        assert_eq!(cap_for(32 * GIB - GIB / 4, None), Some(512 << 20));
        assert_eq!(cap_for(63 * GIB, None), Some(1 << 30));
        assert_eq!(cap_for(0, None), Some(256 << 20));
        assert_eq!(cap_for(63 * GIB, Some("64")), Some(64 << 20));
        assert_eq!(cap_for(63 * GIB, Some("0")), None);
        assert_eq!(cap_for(63 * GIB, Some("off")), None);
        assert_eq!(parse_index_mode(None), IndexMode::Off);
        assert_eq!(parse_index_mode(Some("1")), IndexMode::On);
        assert_eq!(parse_index_mode(Some("verify")), IndexMode::Verify);
        assert_eq!(parse_index_mode(Some("0")), IndexMode::Off);
    }

    #[test]
    fn blob_index_matches_metadata() {
        let root = std::env::temp_dir().join(format!("larp-blob-index-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("entries");
        let whole = name("compute", b"root", &[b"a".as_slice()], "");
        let short = name("compute", b"root", &[b"b".as_slice()], "");
        let absent = name("compute", b"root", &[b"c".as_slice()], "");
        let queued = name("compute", b"root", &[b"d".as_slice()], "");
        let later = name("compute", b"root", &[b"e".as_slice()], "");
        write(&dir, &whole, &[7u8; 100], false, None);
        // An entry no longer than the header is no entry; nor a temporary.
        let short_path = path_of(&dir, &short);
        std::fs::create_dir_all(short_path.parent().unwrap()).unwrap();
        std::fs::write(&short_path, [0u8; HEADER]).unwrap();
        let tmp = path_of(&dir, &absent).with_extension("123.0.tmp");
        std::fs::create_dir_all(tmp.parent().unwrap()).unwrap();
        std::fs::write(&tmp, [0u8; 200]).unwrap();
        let mut store = Store::new(&root, Scope::Wine { pix: false, vkd3d: None });
        store.entries = Some(dir.clone());
        let by_disk = Store { entries: Some(dir.clone()), pending: store.pending.clone(), index: None, index_mode: IndexMode::Off };
        let index = Arc::new(Index::new());
        store.index = Some(index.clone());
        store.index_mode = IndexMode::On;
        // Before it is read the disk answers.
        assert_eq!(index.contains(&whole), None);
        assert!(store.on_disk(&whole));
        assert_eq!(index.fill(&dir), 1);
        for n in [&whole, &short, &absent, &queued, &later] {
            assert_eq!(store.on_disk(n), by_disk.on_disk(n), "{n}");
        }
        assert_eq!(index.contains(&whole), Some(true));
        assert_eq!(index.contains(&short), Some(false));
        // Queued for the writers: on disk for both.
        store.pending.lock().unwrap().insert(queued.clone(), Arc::from(&[1u8; 50][..]));
        assert!(store.on_disk(&queued) && by_disk.on_disk(&queued));
        // Written after the index was read: the index has it.
        write(&dir, &later, &[9u8; 64], false, Some(&index));
        assert_eq!(index.contains(&later), Some(true));
        assert!(store.on_disk(&later) && by_disk.on_disk(&later));
        // Verify mode takes the disk's answer.
        store.index_mode = IndexMode::Verify;
        for n in [&whole, &short, &absent, &later] {
            assert_eq!(store.on_disk(n), by_disk.on_disk(n), "{n}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The compiler guard (`LARP_COMPILER_GUARD`): its vendor gating and its SEH frame, with a fault
/// made in a stub (larp-amd fdfe2bd8's tests, GPL-3.0-or-later, and FAVELA's vendor cases).
#[cfg(test)]
mod seh_tests {
    use super::*;
    use crate::amdgen::Vendor;

    #[test]
    fn set_aside_lines_read_back() {
        let mut text = String::from("# pipelines the driver's compiler faulted on\n\n");
        text.push_str(&set_aside_line("0123abcd", "graphics", 0xC000_0005, 1_797_400_000));
        text.push_str(&set_aside_line("feedbeef", "compute", 0xE06D_7363, 1_797_400_001));
        assert!(text.contains("0123abcd\tgraphics\t0xc0000005\t1797400000\n"), "{text}");
        let names = super::parse_set_aside(&text);
        assert_eq!(names.len(), 2);
        assert!(names.contains("0123abcd") && names.contains("feedbeef"));
        assert!(super::parse_set_aside("").is_empty());
        assert!(super::parse_set_aside("onlyname\n").contains("onlyname"));
    }

    #[test]
    fn guard_is_on_for_amd_and_intel_only_unless_set() {
        assert!(compiler_guard_for(parse_compiler_guard(None), Vendor::Amd));
        assert!(compiler_guard_for(parse_compiler_guard(None), Vendor::Intel));
        assert!(!compiler_guard_for(parse_compiler_guard(Some("0")), Vendor::Intel));
        for other in [Vendor::Nvidia, Vendor::Other] {
            assert!(!compiler_guard_for(parse_compiler_guard(None), other), "{other:?}");
            assert!(!compiler_guard_for(parse_compiler_guard(Some("junk")), other), "{other:?}");
            // Forced on (the NVIDIA smoke test of the plan): on whatever the card.
            assert!(compiler_guard_for(parse_compiler_guard(Some(" ON ")), other), "{other:?}");
        }
        for off in ["0", "off", "false"] {
            assert!(!compiler_guard_for(parse_compiler_guard(Some(off)), Vendor::Amd), "{off:?}");
        }
    }

    #[test]
    fn seh_guard_passes_normal_return() {
        assert_eq!(seh_guarded(|| 42u32).ok(), Some(42));
        unsafe extern "C" fn ok_fn(ctx: *mut std::ffi::c_void) {
            unsafe { *ctx.cast::<u32>() = 42 };
        }
        let mut out = 0u32;
        let mut fault = SehFault::default();
        // SAFETY: `ok_fn` writes the u32 `out` points to.
        let ok = unsafe { larp_seh_call(ok_fn, (&raw mut out).cast(), &raw mut fault, 0) };
        assert_eq!(ok, 1);
        assert_eq!(out, 42);
        assert_eq!(fault.code, 0);
    }

    /// A null write inside another module than ours (the C runtime's `memset`, as a fault inside
    /// a driver's compiler) is caught and reported, with the tests' `any_module`. (The layer
    /// passes 0: only a fault inside `amdxc64.dll` is caught there, any other ends the run,
    /// `seh_guard.c`: not testable in-process without AMD's driver.)
    #[cfg(target_env = "msvc")]
    #[test]
    fn seh_guard_catches_a_null_write_in_another_module() {
        unsafe extern "C" {
            fn memset(dest: *mut std::ffi::c_void, c: i32, n: usize) -> *mut std::ffi::c_void;
        }
        unsafe extern "C" fn null_write(_ctx: *mut std::ffi::c_void) {
            let at = std::hint::black_box(8usize) as *mut std::ffi::c_void;
            let n = std::hint::black_box(64usize);
            // SAFETY: none: the write faults on purpose, inside vcruntime140.dll.
            unsafe { std::hint::black_box(memset(at, 0, n)) };
        }
        let mut fault = SehFault::default();
        // SAFETY: the fault is caught by the C frame and reported.
        let ok = unsafe { larp_seh_call(null_write, std::ptr::null_mut(), &raw mut fault, 1) };
        assert_eq!(ok, 0);
        assert_eq!(fault.code, 0xC000_0005);
        assert_eq!(fault.access_kind, 1, "a write");
        assert!(fault.access_address >= 8 && fault.access_address < 8 + 64, "{:#x}", fault.access_address);
        assert_ne!(fault.address, 0);
        let at = locate_fault_address(fault.address as usize).to_ascii_lowercase();
        assert!(at.contains('+') && !at.contains("larp_gpu"), "{at}");
    }
}
