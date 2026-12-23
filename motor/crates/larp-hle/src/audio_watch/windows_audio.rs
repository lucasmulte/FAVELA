//! Windows' side: which device is the default, our sessions' meter, and the notifications of
//! changes. Raw COM, as `gameinput::haptics` does.

use std::ffi::c_void;
use std::sync::atomic::Ordering;

use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows_sys::core::GUID;

use super::DEVICE_CHANGES;
use super::judge::Meter;

pub(super) const CLSID_MM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
pub(super) const IID_IMM_DEVICE_ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const IID_IMM_NOTIFICATION_CLIENT: GUID = GUID::from_u128(0x7991eec9_7e89_4d85_8390_6c703cec60c0);
pub(super) const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_IAUDIO_SESSION_MANAGER2: GUID = GUID::from_u128(0x77aa99a0_1bd6_484f_8bc7_2c654c9a9b6f);
const IID_IAUDIO_SESSION_CONTROL2: GUID = GUID::from_u128(0xbfb7ff88_7239_4fc9_8fa2_07c950be9c6d);
const IID_IAUDIO_METER_INFORMATION: GUID = GUID::from_u128(0xc02216f6_8c67_4b5b_9d00_d008e73e0064);
const IID_ISIMPLE_AUDIO_VOLUME: GUID = GUID::from_u128(0x87ce5498_68d6_44e5_9215_6da47ef883d8);
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const RENDER: i32 = 0;
const CONSOLE: i32 = 0;
/// The sessions are listed again this often (one may be new).
const LIST_MS: u64 = 10_000;

type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
/// A method whose only argument is where to put what it gives.
pub(super) type Get<T> = unsafe extern "system" fn(*mut c_void, *mut T) -> i32;

/// Entry `index` of the table of methods of `object`.
///
/// # Safety
/// `object` is a live COM interface, and `F` the signature of that entry.
pub(super) unsafe fn method<F: Copy>(object: *mut c_void, index: usize) -> F {
    // SAFETY: a live interface starts with its table.
    unsafe { std::mem::transmute_copy(&*(*(object as *const *const usize)).add(index)) }
}

/// Whether two ids are the same.
pub(super) fn same(a: &GUID, b: &GUID) -> bool {
    (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
}

/// A COM interface pointer we own one reference of; never null.
pub(super) struct Com(pub(super) *mut c_void);

impl Com {
    /// # Safety
    /// `F` is the signature of entry `index` of the object's table.
    pub(super) unsafe fn method<F: Copy>(&self, index: usize) -> F {
        // SAFETY: the caller's.
        unsafe { method(self.0, index) }
    }

    /// The interface a call gives through its last argument.
    pub(super) fn given(call: impl FnOnce(*mut *mut c_void) -> i32) -> Option<Com> {
        let mut p = std::ptr::null_mut();
        (call(&mut p) >= 0 && !p.is_null()).then(|| Com(p))
    }

    /// The pointer, with our reference of it.
    pub(super) fn into_raw(self) -> *mut c_void {
        let p = self.0;
        std::mem::forget(self);
        p
    }

    fn query(&self, iid: &GUID) -> Option<Com> {
        // SAFETY: IUnknown::QueryInterface.
        Com::given(|p| unsafe { self.method::<Query>(0)(self.0, iid, p) })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: IUnknown::Release of our reference.
        unsafe { self.method::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
    }
}

/// Our `IMMNotificationClient`: it counts; never freed.
#[repr(C)]
struct Client {
    table: &'static Table,
}

#[repr(C)]
struct Table {
    query: Query,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    state_changed: unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32,
    added: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    removed: unsafe extern "system" fn(*mut c_void, *const u16) -> i32,
    default_changed: unsafe extern "system" fn(*mut c_void, i32, i32, *const u16) -> i32,
    property_changed: unsafe extern "system" fn(*mut c_void, *const u16, *const c_void) -> i32,
}

static CLIENT: Client = Client {
    table: &Table {
        query,
        add_ref: one,
        release: one,
        state_changed,
        added: nothing,
        removed: nothing,
        default_changed,
        property_changed,
    },
};

unsafe extern "system" fn query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    // SAFETY: COM's own arguments.
    unsafe {
        if same(&*iid, &IID_IUNKNOWN) || same(&*iid, &IID_IMM_NOTIFICATION_CLIENT) {
            out.write(this);
            0
        } else {
            out.write(std::ptr::null_mut());
            E_NOINTERFACE
        }
    }
}

unsafe extern "system" fn one(_: *mut c_void) -> u32 {
    1
}

unsafe extern "system" fn nothing(_: *mut c_void, _: *const u16) -> i32 {
    0
}

unsafe extern "system" fn state_changed(_: *mut c_void, _: *const u16, _: u32) -> i32 {
    DEVICE_CHANGES.fetch_add(1, Ordering::AcqRel);
    0
}

unsafe extern "system" fn default_changed(_: *mut c_void, flow: i32, role: i32, _: *const u16) -> i32 {
    if (flow, role) == (RENDER, CONSOLE) {
        DEVICE_CHANGES.fetch_add(1, Ordering::AcqRel);
    }
    0
}

unsafe extern "system" fn property_changed(_: *mut c_void, _: *const u16, _: *const c_void) -> i32 {
    0
}

struct Session {
    meter: Com,
    volume: Option<Com>,
}

pub(super) struct Watch {
    devices: Option<Com>,
    sessions: Vec<Session>,
    listed: Option<u64>,
}

impl Watch {
    /// On the thread that uses it.
    pub fn new() -> Watch {
        // SAFETY: COM on this thread of ours, and the enumerator's documented creation.
        let devices = unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            Com::given(|p| CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, p))
        };
        let told = devices.as_ref().is_some_and(|d| {
            // SAFETY: IMMDeviceEnumerator::RegisterEndpointNotificationCallback, with a static client.
            unsafe { d.method::<unsafe extern "system" fn(*mut c_void, *const Client) -> i32>(6)(d.0, &CLIENT) >= 0 }
        });
        if !told {
            tracing::warn!(target: "larp_gpu::host", "audio: Windows does not tell us of device changes: the title on a wrong playback device goes unnoticed");
        }
        Watch { devices, sessions: Vec::new(), listed: None }
    }

    /// The sessions are those of the output before.
    pub fn forget(&mut self) {
        self.sessions.clear();
        self.listed = None;
    }

    fn default_id(&self) -> Option<Vec<u16>> {
        let devices = self.devices.as_ref()?;
        // SAFETY: GetDefaultAudioEndpoint, then IMMDevice::GetId, whose string is freed.
        unsafe {
            let get: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 = devices.method(4);
            let device = Com::given(|p| get(devices.0, RENDER, CONSOLE, p))?;
            let mut id: *mut u16 = std::ptr::null_mut();
            if device.method::<Get<*mut u16>>(5)(device.0, &mut id) < 0 || id.is_null() {
                return None;
            }
            let length = (0..512).take_while(|&i| *id.add(i) != 0).count();
            let text = std::slice::from_raw_parts(id, length).to_vec();
            CoTaskMemFree(id.cast());
            Some(text)
        }
    }

    /// Whether the device the title has open (its id's pointer at `at`) is the one it should
    /// have: Windows' default, or the one chosen in its place (`super::route`); `None` when
    /// either is not known.
    pub fn title_on_default(&self, at: usize) -> Option<bool> {
        let title = String::from_utf16_lossy(&title_id(at)?);
        // SAFETY: Windows' own enumerator, live while `self` is.
        let chosen = self.devices.as_ref().and_then(|d| unsafe { super::route::wanted_id(d.0) });
        let wanted = match chosen {
            Some(id) => id,
            None => String::from_utf16_lossy(&self.default_id()?),
        };
        Some(title.eq_ignore_ascii_case(&wanted))
    }

    /// The loudest of this process' sessions on the title's device.
    pub fn meter(&mut self, at: usize, now: u64) -> Option<Meter> {
        if self.listed.is_none_or(|l| now - l >= LIST_MS) {
            self.listed = Some(now);
            self.sessions = title_id(at).and_then(|id| self.list(id)).unwrap_or_default();
        }
        let mut all: Option<Meter> = None;
        for s in &self.sessions {
            let (mut peak, mut volume, mut mute) = (0f32, 1f32, 0i32);
            // SAFETY: IAudioMeterInformation::GetPeakValue, ISimpleAudioVolume's getters.
            unsafe {
                if s.meter.method::<Get<f32>>(3)(s.meter.0, &mut peak) < 0 {
                    continue;
                }
                if let Some(v) = &s.volume {
                    v.method::<Get<f32>>(4)(v.0, &mut volume);
                    v.method::<Get<i32>>(6)(v.0, &mut mute);
                }
            }
            let muted = mute != 0 || volume <= 0.0;
            all = Some(all.map_or(Meter { peak, muted }, |a| Meter { peak: a.peak.max(peak), muted: a.muted && muted }));
        }
        all
    }

    fn list(&self, mut id: Vec<u16>) -> Option<Vec<Session>> {
        let devices = self.devices.as_ref()?;
        id.push(0);
        let mut found = Vec::new();
        // SAFETY: COM calls by their documented tables, with arguments of ours.
        unsafe {
            let device_of: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32 = devices.method(5);
            let device = Com::given(|p| device_of(devices.0, id.as_ptr(), p))?;
            let activate: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32 = device.method(3);
            let manager = Com::given(|p| activate(device.0, &IID_IAUDIO_SESSION_MANAGER2, CLSCTX_ALL, std::ptr::null(), p))?;
            let list = Com::given(|p| manager.method::<Get<*mut c_void>>(5)(manager.0, p))?;
            let item: unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32 = list.method(4);
            let mut count = 0i32;
            list.method::<Get<i32>>(3)(list.0, &mut count);
            for i in 0..count {
                let control = Com::given(|p| item(list.0, i, p)).and_then(|c| c.query(&IID_IAUDIO_SESSION_CONTROL2));
                let Some(control) = control else { continue };
                let mut pid = 0u32;
                if control.method::<Get<u32>>(14)(control.0, &mut pid) < 0 || pid != std::process::id() {
                    continue;
                }
                if let Some(meter) = control.query(&IID_IAUDIO_METER_INFORMATION) {
                    found.push(Session { meter, volume: control.query(&IID_ISIMPLE_AUDIO_VOLUME) });
                }
            }
        }
        Some(found)
    }
}

/// The id of the device the title has open: a string its recovery frees when it opens
/// another, so it is copied by a read that fails instead of faulting.
fn title_id(at: usize) -> Option<Vec<u16>> {
    fn copy<T>(from: usize, to: &mut [T]) -> bool {
        use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
        // SAFETY: this process' memory, into a buffer as long as asked.
        unsafe { ReadProcessMemory(GetCurrentProcess(), from as _, to.as_mut_ptr().cast(), size_of_val(to), std::ptr::null_mut()) != 0 }
    }
    let mut pointer = [0usize];
    if !copy(at, &mut pointer) || pointer[0] == 0 {
        return None;
    }
    let mut text = [0u16; 128];
    if !copy(pointer[0], &mut text) && !copy(pointer[0], &mut text[..64]) {
        return None;
    }
    let end = text.iter().position(|&c| c == 0).filter(|&n| n > 0)?;
    Some(text[..end].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows' side on this PC: the default's id is read as the title's would be, and its
    /// sessions are listed. Nothing is played.
    #[test]
    #[ignore = "needs a playback device"]
    fn the_default_device_is_read() {
        let mut w = Watch::new();
        let Some(mut id) = w.default_id() else {
            // As after the one output of a PC is unplugged: unknown, not "another device".
            let name = [b'x' as u16, 0];
            let mut page = [0u16; 128];
            page[..2].copy_from_slice(&name);
            let pointer = page.as_ptr();
            assert_eq!(w.title_on_default(&raw const pointer as usize), None);
            eprintln!("no default playback device now: the rest is not tested");
            return;
        };
        id.resize(128, 0);
        let pointer = id.as_ptr();
        assert_eq!(w.title_on_default(&raw const pointer as usize), Some(true));
        assert!(w.list(w.default_id().unwrap()).is_some(), "the session manager answers");
        assert_eq!(w.meter(&raw const pointer as usize, 0), None, "no session of this process");
        id[3] = b'?'.into();
        let pointer = id.as_ptr();
        assert_eq!(w.title_on_default(&raw const pointer as usize), Some(false));
    }

    #[test]
    fn a_bad_id_pointer_is_unknown() {
        assert_eq!(title_id(0), None);
        let wild = 0x10usize;
        assert_eq!(title_id(&raw const wild as usize), None);
    }
}
