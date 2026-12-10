//! The display and what the system shell does for a title: HDR mode, screen
//! timeout deferrals, launching URIs, screenshots.
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::xasync::E_INVALIDARG;
use super::xgameruntime::{
    Guid, HRESULT, Interface, Methods, NOT_SUPPORTED, Object, S_OK, add_ref, missing, put, text,
};

/// HDR mode; asked for with this interface id since 2020.
pub const HDR_PROVIDER: Guid = Guid::new(
    0x03f0_fe74,
    0xfdd9,
    0x4e5c,
    [0xb6, 0x30, 0xf9, 0x33, 0x9c, 0x47, 0xac, 0xc5],
);
pub const HDR_IID: Guid = Guid::new(
    0x35f0_7670,
    0x706e,
    0x4bfb,
    [0x94, 0x76, 0x09, 0x07, 0x98, 0xc5, 0xeb, 0xf3],
);
/// Launching URIs and screen timeout deferrals; the interface id is the
/// provider's.
pub const SHELL: Guid = Guid::new(
    0x1b33_9674,
    0x328d,
    0x4283,
    [0xa2, 0x00, 0x31, 0x71, 0xf1, 0x8d, 0x36, 0x39],
);
/// Screenshots and clips.
pub const CAPTURE_PROVIDER: Guid = Guid::new(
    0xa4f1_aee2,
    0x4bf1,
    0x4485,
    [0xb0, 0x08, 0xa7, 0xc2, 0x6d, 0x52, 0xac, 0x27],
);
/// As the title (2026) asks for it; it calls 0x28 (take a screenshot, its
/// photo mode's "save photo") with the public API's arguments.
pub const CAPTURE_IID_2026: Guid = Guid::new(
    0x22e6_72d7,
    0xb4e3,
    0x406c,
    [0xbd, 0x50, 0x8f, 0x0d, 0x25, 0x23, 0x6f, 0x9e],
);

pub static HDR_OBJECT: Object = Object::new("hdr", &HDR_VTABLE);
pub static SHELL_OBJECT: Object = Object::new("shell", &SHELL_VTABLE);
pub static CAPTURE_OBJECT: Object = Object::new("capture", &CAPTURE_VTABLE);

pub const INTERFACES: &[Interface] = &[
    (HDR_PROVIDER, HDR_IID, &HDR_OBJECT),
    (SHELL, SHELL, &SHELL_OBJECT),
    (CAPTURE_PROVIDER, CAPTURE_IID_2026, &CAPTURE_OBJECT),
];

type This = *const Object;

/// 1: enabled (HDR10 when `LARP_HDR=1` and the display is in HDR), 2: disabled (SDR).
extern "system" fn try_enable_hdr(_: This, preference: u32, info: *mut c_void) -> u32 {
    if let Some([min, max, max_full]) = larp_gpu::hdr::display_info() {
        if !info.is_null() {
            // XDisplayHdrModeInfo: { f32 minToneMapLuminance, maxToneMapLuminance, maxFullFrameToneMapLuminance }
            // SAFETY: title-provided out struct of 3 f32s.
            unsafe {
                let out = info.cast::<[f32; 3]>();
                out.write([min, max, max_full]);
            }
        }
        tracing::info!(preference, min, max, max_full, "HDR mode: enabled (HDR10)");
        return 1;
    }
    tracing::debug!(preference, "HDR mode: disabled (SDR presentation)");
    2
}

/// Nothing launches URIs for the title: no store, browser or console app
/// exists here, and the console's are online services.
extern "system" fn launch_uri(_: This, _user: *const c_void, uri: *const c_char) -> HRESULT {
    tracing::debug!(uri = text(uri).unwrap_or_default(), "URI: not launched");
    NOT_SUPPORTED
}

/// A deferral keeps the host display on, as on the console, through a
/// power request; the handle is that request.
extern "system" fn acquire_deferral(_: This, out: *mut *mut c_void) -> HRESULT {
    use windows_sys::Win32::System::Power::{
        PowerCreateRequest, PowerRequestDisplayRequired, PowerSetRequest,
    };
    use windows_sys::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT,
    };
    if out.is_null() {
        return super::xasync::E_INVALIDARG;
    }
    let mut reason: Vec<u16> = "Title display deferral\0".encode_utf16().collect();
    let mut context = REASON_CONTEXT {
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        ..Default::default()
    };
    context.Reason.SimpleReasonString = reason.as_mut_ptr();
    // SAFETY: a valid context; the string is copied by the call.
    let request = unsafe { PowerCreateRequest(&context) };
    if request as isize == -1 {
        return last_error();
    }
    // SAFETY: the request we just created.
    if unsafe { PowerSetRequest(request, PowerRequestDisplayRequired) } == 0 {
        let hr = last_error();
        // SAFETY: as above; not handed out.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(request) };
        return hr;
    }
    put(out, request)
}

extern "system" fn close_deferral(_: This, handle: *mut c_void) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Power::{PowerClearRequest, PowerRequestDisplayRequired};
    if !handle.is_null() {
        // SAFETY: a request from `acquire_deferral`.
        unsafe {
            PowerClearRequest(handle, PowerRequestDisplayRequired);
            CloseHandle(handle);
        }
    }
}

fn last_error() -> HRESULT {
    // SAFETY: no preconditions.
    let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    (0x8007_0000 | (code & 0xffff)) as i32
}

// ---------------------------------------------------------------- screenshots

/// `APPCAPTURE_MAX_LOCALID_LENGTH` (XAppCapture.h): a local id's room, its NUL included.
const LOCAL_ID_LENGTH: usize = 250;
/// `XAppCaptureScreenshotFormatFlag::SDR` (a `uint16_t` enum; `HDR` is 2).
const SDR: u16 = 1;
/// `HRESULT_FROM_WIN32(ERROR_FILE_NOT_FOUND)`.
const NOT_FOUND: HRESULT = 0x8007_0002_u32 as i32;
/// The longest the opening of a stream waits for a frame to be presented for
/// its photo: hardly any, for the caller may be the very thread that presents
/// (or one it waits on), and no frame comes while it waits.
const ASKED_WAIT: Duration = Duration::from_millis(100);
/// The longest it waits for a photo read back to be written: the encoding is
/// on a thread of its own, a 4K photo's in about a second.
const WRITE_WAIT: Duration = Duration::from_secs(5);

/// `XAppCaptureTakeScreenshotResult` (XAppCapture.h): the shot's local id,
/// NUL-terminated, then the formats it was saved in (at 250; 252 bytes).
#[repr(C)]
pub struct ScreenshotResult {
    pub local_id: [u8; LOCAL_ID_LENGTH],
    pub formats: u16,
}

/// The photos named this session, perhaps not yet written: no two shots get one name.
static NAMED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// `XAppCaptureTakeScreenshot(user, result)`: the title's photo mode saving a
/// photo. The console shows a toast and keeps the picture with its captures;
/// here the next frame presented is saved whole as
/// `<gallery>\foto-<local time>.jpg`, its `.json` beside it
/// (`larp_gpu::photo`), for the launcher's gallery. The result is filled at
/// once, as the console's is: the local id is the file's name
/// (`favela-<local time>[-n]`), which the stream functions (not in the table
/// yet) open; SDR only.
extern "system" fn take_screenshot(_: This, _user: *const c_void, result: *mut ScreenshotResult) -> HRESULT {
    if result.is_null() {
        return E_INVALIDARG;
    }
    let Some(folder) = super::saveinfo::gallery_dir() else {
        tracing::warn!("screenshot: not taken: no gallery to keep it in");
        return NOT_SUPPORTED;
    };
    let now = super::saveinfo::unix_now();
    let path = {
        let mut named = NAMED.lock().unwrap_or_else(|e| e.into_inner());
        let path = free_name(&folder, &super::saveinfo::point_name(now), |p| {
            p.exists() || p.with_extension("json").exists() || named.iter().any(|n| n == p)
        });
        named.push(path.clone());
        path
    };
    let id = local_id_of(&path);
    // SAFETY: checked non-null; the title passes room for the result.
    fill(unsafe { &mut *result }, &id);
    tracing::debug!(path = %path.display(), local_id = %id, "screenshot: asked for: the next frame presented");
    #[cfg(not(test))]
    larp_gpu::photo::request_with(
        path,
        Some(Box::new(move |width, height| gallery_line(now, width, height))),
        larp_gpu::photo::Options::GALLERY,
    );
    S_OK
}

/// The result of a shot with local id `id` (cut to fit), in SDR.
fn fill(result: &mut ScreenshotResult, id: &str) {
    result.local_id = [0; LOCAL_ID_LENGTH];
    let bytes = &id.as_bytes()[..id.len().min(LOCAL_ID_LENGTH - 1)];
    result.local_id[..bytes.len()].copy_from_slice(bytes);
    result.formats = SDR;
}

/// `<folder>\foto-<stamp>.jpg`, or `foto-<stamp>-2.jpg`, `-3`... the first
/// not `taken`.
fn free_name(folder: &Path, stamp: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    std::iter::once(folder.join(format!("foto-{stamp}.jpg")))
        .chain((2u32..).map(|n| folder.join(format!("foto-{stamp}-{n}.jpg"))))
        .find(|p| !taken(p))
        .expect("a free name")
}

/// The local id of the photo at `path`: `foto-<rest>.jpg` is `favela-<rest>`.
fn local_id_of(path: &Path) -> String {
    let stem = path.file_stem().map(|s| s.to_string_lossy()).unwrap_or_default();
    format!("favela-{}", stem.strip_prefix("foto-").unwrap_or(&stem))
}

/// The photo in `gallery` of local id `id`; none for an id not of ours.
fn path_of(gallery: &Path, id: &str) -> Option<PathBuf> {
    let rest = id.strip_prefix("favela-")?;
    let ours = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    ours.then(|| gallery.join(format!("foto-{rest}.jpg")))
}

/// The line of JSON beside a photo of the gallery, taken at `t` (seconds
/// since 1970), `width` by `height`.
fn gallery_line(t: i64, width: u32, height: u32) -> String {
    format!("{{\"versao\":1,\"t\":{t},\"largura\":{width},\"altura\":{height},\"origem\":\"jogo\"}}")
}

/// The open streams: a handle's number and the bytes of its photo (the JPEG).
static STREAMS: Mutex<Vec<(usize, Vec<u8>)>> = Mutex::new(Vec::new());

fn streams() -> std::sync::MutexGuard<'static, Vec<(usize, Vec<u8>)>> {
    STREAMS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A new stream of `bytes`; its handle.
fn open_stream(bytes: Vec<u8>) -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    streams().push((handle, bytes));
    handle
}

/// The bytes of the photo at `path`, once written: waited for at most `asked`
/// while no frame was presented for it, and at most `written` while its file
/// is being written.
fn photo_bytes(path: &Path, asked: Duration, written: Duration) -> Result<Vec<u8>, HRESULT> {
    use larp_gpu::photo::Stage;
    let start = Instant::now();
    let mut writing_since = None;
    while !path.exists() {
        match larp_gpu::photo::stage(path) {
            // Perhaps written between the look at the file and this: looked at again.
            None if path.exists() => break,
            None => {
                tracing::warn!(path = %path.display(), "screenshot stream: not opened: no such photo (not taken, or no frame came for it)");
                return Err(NOT_FOUND);
            }
            Some(Stage::Asked) if start.elapsed() > asked => {
                tracing::warn!(path = %path.display(), "screenshot stream: not opened: no frame presented yet since the shot (not waited for: the caller may be the one to present it)");
                return Err(NOT_FOUND);
            }
            Some(Stage::Asked) => {}
            Some(Stage::Writing) => {
                if writing_since.get_or_insert_with(Instant::now).elapsed() > written {
                    tracing::warn!(path = %path.display(), "screenshot stream: not opened: the photo was not written in {} s", written.as_secs());
                    return Err(NOT_FOUND);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::read(path).map_err(|e| {
        tracing::warn!(path = %path.display(), %e, "screenshot stream: not opened: the photo could not be read");
        NOT_FOUND
    })
}

/// `XAppCaptureOpenScreenshotStream(localId, format, handle, totalBytes)`: the
/// photo's JPEG, the file the launcher shows; SDR only, as the shot's result
/// says. Not in the table yet (see `CAPTURE_VTABLE`): to go in at its slot once
/// a run's log shows the title calling it.
#[allow(dead_code)]
extern "system" fn open_screenshot_stream(
    _: This,
    local_id: *const c_char,
    format: u32,
    handle: *mut *mut c_void,
    total: *mut u64,
) -> HRESULT {
    // A first argument that is no string (a number, a handle of another call
    // at this slot) is not read as one.
    if (local_id as usize) < 0x1_0000 || handle.is_null() {
        tracing::warn!(local_id = local_id as usize, "screenshot stream: not opened: no local id (or no room for the handle)");
        return E_INVALIDARG;
    }
    let Some(id) = text(local_id) else {
        return E_INVALIDARG;
    };
    if format as u16 & SDR == 0 {
        tracing::warn!(local_id = %id, format = format as u16, "screenshot stream: not opened: only SDR photos are kept");
        return E_INVALIDARG;
    }
    let Some(path) = super::saveinfo::gallery_dir().and_then(|g| path_of(&g, &id)) else {
        tracing::warn!(local_id = %id, "screenshot stream: not opened: not a local id of ours");
        return NOT_FOUND;
    };
    let bytes = match photo_bytes(&path, ASKED_WAIT, WRITE_WAIT) {
        Ok(bytes) => bytes,
        Err(hr) => return hr,
    };
    let size = bytes.len() as u64;
    if !total.is_null() {
        // SAFETY: the title's optional out value, checked non-null.
        unsafe { total.write(size) };
    }
    let stream = open_stream(bytes);
    tracing::debug!(local_id = %id, size, "screenshot stream: opened");
    put(handle, stream as *mut c_void)
}

/// `XAppCaptureReadScreenshotStream(handle, startPosition, bytesToRead, buffer, bytesWritten)`:
/// up to `size` bytes from `start`; none past the end. Not in the table yet, as
/// the opening.
#[allow(dead_code)]
extern "system" fn read_screenshot_stream(
    _: This,
    handle: *mut c_void,
    start: u64,
    size: u32,
    buffer: *mut u8,
    written: *mut u32,
) -> HRESULT {
    if written.is_null() || (buffer.is_null() && size > 0) {
        return E_INVALIDARG;
    }
    let streams = streams();
    let Some((_, bytes)) = streams.iter().find(|(h, _)| *h == handle as usize) else {
        tracing::warn!(handle = handle as usize, "screenshot stream: not read: no such stream");
        return E_INVALIDARG;
    };
    let from = start.min(bytes.len() as u64) as usize;
    let n = (bytes.len() - from).min(size as usize);
    // SAFETY: the title's buffer has room for `size` bytes, and `n` is at most that.
    unsafe { std::ptr::copy_nonoverlapping(bytes[from..].as_ptr(), buffer, n) };
    put(written, n as u32)
}

/// `XAppCaptureCloseScreenshotStream(handle)`. Not in the table yet, as the opening.
#[allow(dead_code)]
extern "system" fn close_screenshot_stream(_: This, handle: *mut c_void) -> HRESULT {
    let mut streams = streams();
    match streams.iter().position(|(h, _)| *h == handle as usize) {
        Some(i) => {
            streams.swap_remove(i);
            S_OK
        }
        None => {
            tracing::warn!(handle = handle as usize, "screenshot stream: not closed: no such stream");
            E_INVALIDARG
        }
    }
}

static HDR_VTABLE: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    try_enable_hdr as *const (), // 0x20
]);

static SHELL_VTABLE: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    launch_uri as *const (),       // 0x18
    acquire_deferral as *const (), // 0x20
    close_deferral as *const (),   // 0x28
]);

/// Past 0x28 no slot is seen called, and which call each is is not known: the
/// table does not follow XAppCapture.h's order (there the shot comes after the
/// clips' and the user records' calls, here right after the diagnostic clip).
/// They answer "not implemented" with the log, naming the slot, rather than a
/// call past the table; the stream functions above go in once a log shows
/// their slots.
static CAPTURE_VTABLE: Methods<11> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),    // 0x18 diagnostic screenshot
    missing::<4> as *const (),    // 0x20 diagnostic clip
    take_screenshot as *const (), // 0x28
    missing::<6> as *const (),    // 0x30
    missing::<7> as *const (),    // 0x38
    missing::<8> as *const (),    // 0x40
    missing::<9> as *const (),    // 0x48
    missing::<10> as *const (),   // 0x50
]);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shot_s_result_is_laid_out_as_the_header_s_and_filled() {
        assert_eq!(std::mem::size_of::<ScreenshotResult>(), 252);
        assert_eq!(std::mem::offset_of!(ScreenshotResult, formats), 250);
        let mut result = ScreenshotResult { local_id: [0xcc; LOCAL_ID_LENGTH], formats: 0xffff };
        fill(&mut result, "favela-20261209-153000-2");
        let id = std::ffi::CStr::from_bytes_until_nul(&result.local_id).unwrap();
        assert_eq!(id.to_str().unwrap(), "favela-20261209-153000-2");
        assert!(result.local_id[24..].iter().all(|&b| b == 0));
        assert_eq!(result.formats, SDR);
        // Too long: cut, its NUL kept.
        fill(&mut result, &"x".repeat(400));
        assert_eq!(result.local_id[LOCAL_ID_LENGTH - 2], b'x');
        assert_eq!(result.local_id[LOCAL_ID_LENGTH - 1], 0);
        // No result: an error, nothing taken.
        assert_eq!(take_screenshot(&CAPTURE_OBJECT, std::ptr::null(), std::ptr::null_mut()), E_INVALIDARG);
    }

    #[test]
    fn a_photo_is_named_by_its_time_and_never_over_another() {
        let folder = Path::new(r"C:\fotos\galeria");
        let taken = [folder.join("foto-20261209-153000.jpg"), folder.join("foto-20261209-153000-2.jpg")];
        assert_eq!(free_name(folder, "20261209-153001", |p| taken.iter().any(|t| t == p)), folder.join("foto-20261209-153001.jpg"));
        let third = free_name(folder, "20261209-153000", |p| taken.iter().any(|t| t == p));
        assert_eq!(third, folder.join("foto-20261209-153000-3.jpg"));
        assert_eq!(local_id_of(&third), "favela-20261209-153000-3");
        assert_eq!(local_id_of(&taken[0]), "favela-20261209-153000");
        assert_eq!(path_of(folder, "favela-20261209-153000-3"), Some(third));
        assert_eq!(path_of(folder, "favela-20261209-153000"), Some(taken[0].clone()));
        assert_eq!(path_of(folder, "favela-..\\..\\x"), None);
        assert_eq!(path_of(folder, "favela-"), None);
        assert_eq!(path_of(folder, "outro-20261209"), None);
        // On disk too: the names already there are passed over.
        let disk = std::env::temp_dir().join(format!("larp-galeria-{}-{}", std::process::id(), super::super::saveinfo::unix_now()));
        std::fs::create_dir_all(&disk).unwrap();
        std::fs::write(disk.join("foto-20261209-120000.jpg"), b"x").unwrap();
        std::fs::write(disk.join("foto-20261209-120000-2.json"), b"{}").unwrap();
        let free = free_name(&disk, "20261209-120000", |p| p.exists() || p.with_extension("json").exists());
        assert_eq!(free, disk.join("foto-20261209-120000-3.jpg"));
        let _ = std::fs::remove_dir_all(&disk);
    }

    #[test]
    fn a_gallery_photo_s_json_is_one_line_of_the_contract() {
        assert_eq!(
            gallery_line(1_796_000_000, 3840, 2160),
            r#"{"versao":1,"t":1796000000,"largura":3840,"altura":2160,"origem":"jogo"}"#
        );
    }

    #[test]
    fn a_stream_serves_the_photo_s_bytes_and_closes() {
        let folder = std::env::temp_dir().join(format!("larp-stream-{}-{}", std::process::id(), super::super::saveinfo::unix_now()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("foto-20261209-153000.jpg");
        std::fs::write(&path, b"0123456789").unwrap();
        let bytes = photo_bytes(&path, ASKED_WAIT, WRITE_WAIT).unwrap();
        // No such photo, and none coming: at once, not found.
        let started = Instant::now();
        assert_eq!(photo_bytes(&folder.join("foto-20261209-153001.jpg"), ASKED_WAIT, WRITE_WAIT), Err(NOT_FOUND));
        assert!(started.elapsed() < Duration::from_secs(1));
        // Asked for, no frame presented: not waited for past the short wait
        // (here a long write wait, never reached).
        let asked = folder.join("foto-20261209-153002.jpg");
        larp_gpu::photo::request_with(asked.clone(), None, larp_gpu::photo::Options::GALLERY);
        let started = Instant::now();
        assert_eq!(photo_bytes(&asked, Duration::from_millis(50), Duration::from_secs(60)), Err(NOT_FOUND));
        assert!(started.elapsed() < Duration::from_secs(5));
        // Still asked for, but written meanwhile (as a frame would): read.
        let writer = {
            let asked = asked.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(30));
                std::fs::write(asked, b"jpeg").unwrap();
            })
        };
        assert_eq!(photo_bytes(&asked, Duration::from_secs(5), WRITE_WAIT), Ok(b"jpeg".to_vec()));
        writer.join().unwrap();
        let handle = open_stream(bytes) as *mut c_void;
        let (mut buffer, mut written) = ([0u8; 4], 0u32);
        assert_eq!(read_screenshot_stream(&CAPTURE_OBJECT, handle, 0, 4, buffer.as_mut_ptr(), &mut written), S_OK);
        assert_eq!((&buffer, written), (b"0123", 4));
        assert_eq!(read_screenshot_stream(&CAPTURE_OBJECT, handle, 8, 4, buffer.as_mut_ptr(), &mut written), S_OK);
        assert_eq!((&buffer[..2], written), (&b"89"[..], 2));
        assert_eq!(read_screenshot_stream(&CAPTURE_OBJECT, handle, 99, 4, buffer.as_mut_ptr(), &mut written), S_OK);
        assert_eq!(written, 0);
        assert_eq!(read_screenshot_stream(&CAPTURE_OBJECT, handle, 0, 4, buffer.as_mut_ptr(), std::ptr::null_mut()), E_INVALIDARG);
        assert_eq!(close_screenshot_stream(&CAPTURE_OBJECT, handle), S_OK);
        assert_eq!(close_screenshot_stream(&CAPTURE_OBJECT, handle), E_INVALIDARG);
        assert_eq!(read_screenshot_stream(&CAPTURE_OBJECT, handle, 0, 4, buffer.as_mut_ptr(), &mut written), E_INVALIDARG);
        // An HDR stream is not kept; an id not ours is not found; a first
        // argument that is no pointer is not read.
        let mut out = std::ptr::null_mut();
        assert_eq!(open_screenshot_stream(&CAPTURE_OBJECT, 7 as *const c_char, 1, &mut out, std::ptr::null_mut()), E_INVALIDARG);
        assert_eq!(open_screenshot_stream(&CAPTURE_OBJECT, std::ptr::null(), 1, &mut out, std::ptr::null_mut()), E_INVALIDARG);
        assert_eq!(open_screenshot_stream(&CAPTURE_OBJECT, c"favela-20261209-153000".as_ptr(), 2, &mut out, std::ptr::null_mut()), E_INVALIDARG);
        assert_eq!(open_screenshot_stream(&CAPTURE_OBJECT, c"outro".as_ptr(), 1, &mut out, std::ptr::null_mut()), NOT_FOUND);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
