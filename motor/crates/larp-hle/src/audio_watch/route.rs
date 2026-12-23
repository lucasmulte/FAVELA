//! FAVELA: which playback device the title opens, and the speaker layout it mixes for.
//!
//! Read in the title's code (build `b99f876b…`). Its setup of the output (title+0x43A_EA20,
//! at the start and again at every reopening) makes an `IMMDeviceEnumerator` with
//! `CoCreateInstance`, counts the active playback devices, and opens Windows' default one
//! (`GetDefaultAudioEndpoint(eRender, eConsole)`), whatever it is. So when a DualSense is
//! plugged in by USB and Windows makes the pad's own sound card the default, the game's sound
//! goes to the pad (owner's test of 21/12, 22:46:45: silence until the cable came out).
//!
//! Then the stream manager's opening (title+0x1E7_F580) asks that device's shared format for
//! its channels (`IAudioClient::GetMixFormat`), and from them picks one of its own speaker
//! layouts (the index at title+0x9AB_3C78, set through title+0x43A_EFC0): 2 channels, stereo;
//! 6 without headphones, 5.1; anything else, 7.1.4. The layout says which static objects of
//! `ISpatialAudioClient` the mixer writes, one ring of 32-bit floats per channel. The mixer
//! itself has thirteen layouts ([`TITLE_CHANNELS`]), among them 2.1 and a plain 7.1 that its
//! own rule never picks.
//!
//! Here the title's `CoCreateInstance` is ours: its enumerator is one of ours that forwards
//! every call, and answers `GetDefaultAudioEndpoint` with the device chosen
//! (`LARP_AUDIO_DEVICE`; F10 and the launcher: `audio_device`):
//!
//! - `windows` (the default): Windows' default device, but never a game pad's own sound card
//!   while another device is active: the title then stays on the one it had;
//! - `windows_any`: Windows' default device, as before;
//! - a device's id, or a part of its name: that device while it is active, else as `windows`.
//!
//! And the layout may be chosen (`LARP_AUDIO_LAYOUT`; `audio_layout`): `auto` (the default:
//! the title's own rule), `stereo`, `2.1`, `5.1`, `7.1`. One is used only when the device's
//! format in Windows has its speakers ([`fits`]): asked for on a stereo device, 5.1 would
//! only be folded down by Windows, so the title's own rule stays and the log says why.
//! Nothing is mixed up or down here: every layout is the title's own mix.
//!
//! `LARP_AUDIO_ROUTE=0`: none of it; the title asks Windows itself.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use larp_game::hooks::AudioOutput;
use larp_pe::ImportSymbol;
use windows_sys::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows_sys::core::GUID;

use super::windows_audio::{CLSID_MM_DEVICE_ENUMERATOR, Com, Get, IID_IMM_DEVICE_ENUMERATOR, IID_IUNKNOWN, same};

const IID_IAUDIO_CLIENT: GUID = GUID::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
/// `PKEY_Device_FriendlyName`.
const NAME_KEY: PropertyKey = PropertyKey { id: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const RENDER: i32 = 0;
const CONSOLE: i32 = 0;
const ACTIVE: u32 = 1;
const VT_LPWSTR: u16 = 31;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

// Speakers of a channel mask.
const FRONT: u32 = 0x3;
const CENTER: u32 = 0x4;
const LFE: u32 = 0x8;
const BACK: u32 = 0x30;
const SIDE: u32 = 0x600;

/// Whether the title's device and layout are ours to choose (`LARP_AUDIO_ROUTE`; on).
pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !cfg!(test) && larp_core::switch::asked("LARP_AUDIO_ROUTE").unwrap_or(true))
}

/// The channels of each of the title's speaker layouts, as its table (title+0x65F_44D0) has
/// them: 2.0, 2.1, 4.1, 5.1, 7.1, 4.1.2, 4.1.4, 5.1.2, 5.1.4, 7.1.2, 7.1.4, 2.0 again, and
/// 8.0.4.4.
pub const TITLE_CHANNELS: [u32; 13] = [2, 3, 5, 6, 8, 7, 9, 8, 10, 10, 12, 2, 16];

/// A title's layout as speakers say it.
pub fn title_layout_name(index: u32) -> &'static str {
    const NAMES: [&str; 13] = ["2.0", "2.1", "4.1", "5.1", "7.1", "4.1.2", "4.1.4", "5.1.2", "5.1.4", "7.1.2", "7.1.4", "2.0", "8.0.4.4"];
    NAMES.get(index as usize).copied().unwrap_or("?")
}

/// The layout the title's own rule picks for a device of `channels` (its shared format's),
/// as read at title+0x1E7_F781: with headphones among the devices, 7.1.4 from 7 channels up
/// and stereo under; without, stereo for 2, 5.1 for 6, 7.1.4 for any other count.
pub fn title_rule(channels: u32, headphones: bool) -> u32 {
    let surround = if headphones { channels >= 7 } else { channels != 2 };
    match (surround, channels, headphones) {
        (false, ..) => 0,
        (true, 6, false) => 3,
        (true, ..) => 10,
    }
}

/// A speaker layout of the title's that may be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Stereo,
    TwoOne,
    FiveOne,
    SevenOne,
}

impl Layout {
    const ALL: [Layout; 4] = [Layout::Stereo, Layout::TwoOne, Layout::FiveOne, Layout::SevenOne];

    /// `auto` (or nothing) is `Some(None)`; a word that is none of them, `None`.
    pub fn from_word(word: &str) -> Option<Option<Layout>> {
        let w = word.trim().to_ascii_lowercase();
        if matches!(w.as_str(), "" | "auto" | "default") {
            return Some(None);
        }
        Layout::ALL.into_iter().find(|l| l.word() == w).map(Some)
    }

    pub const fn word(self) -> &'static str {
        match self {
            Layout::Stereo => "stereo",
            Layout::TwoOne => "2.1",
            Layout::FiveOne => "5.1",
            Layout::SevenOne => "7.1",
        }
    }

    /// The title's index of it.
    pub const fn index(self) -> u32 {
        match self {
            Layout::Stereo => 0,
            Layout::TwoOne => 1,
            Layout::FiveOne => 3,
            Layout::SevenOne => 4,
        }
    }

    #[cfg(test)]
    fn from_index(index: u32) -> Option<Layout> {
        Layout::ALL.into_iter().find(|l| l.index() == index)
    }
}

/// Whether a device whose shared format has `channels` and the speakers of `mask` (0: none
/// said) has every speaker of `layout`. 5.1's surround pair may be the side or the back one.
pub fn fits(layout: Layout, channels: u32, mask: u32) -> bool {
    // A format that names no speakers has the usual ones of its count.
    let mask = match (mask, channels) {
        (0, 3) => FRONT | LFE,
        (0, 6) => FRONT | CENTER | LFE | BACK,
        (0, 8) => FRONT | CENTER | LFE | BACK | SIDE,
        (0, _) => FRONT,
        (m, _) => m,
    };
    let has = |speakers: u32| mask & speakers == speakers;
    match layout {
        Layout::Stereo => true,
        Layout::TwoOne => has(LFE),
        Layout::FiveOne => has(CENTER | LFE) && (has(BACK) || has(SIDE)),
        Layout::SevenOne => has(CENTER | LFE | BACK | SIDE),
    }
}

/// Which device the title opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Windows' default, but not a game pad's own sound card while there is another.
    Windows,
    /// Windows' default, whatever it is.
    WindowsAny,
    /// The device of this id, or with this in its name.
    Device(String),
}

impl Choice {
    pub fn from_word(word: &str) -> Choice {
        let w = word.trim();
        match w.to_ascii_lowercase().as_str() {
            "" | "windows" | "default" | "auto" => Choice::Windows,
            "windows_any" | "any" => Choice::WindowsAny,
            _ => Choice::Device(w.to_owned()),
        }
    }
}

/// An active playback device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    /// A game pad's own sound card.
    pub pad: bool,
    /// Its shared format in Windows; 0 where not read.
    pub channels: u32,
    pub mask: u32,
    pub rate: u32,
    pub bits: u32,
}

/// Whether a playback device of this name is a game pad's own sound card: the DualSense's and
/// the DualShock 4's ("Wireless Controller"), as `gameinput::haptics` tells them.
pub fn pad_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("dualsense") || n.contains("wireless controller")
}

/// Why a device was picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Windows' default.
    Default,
    /// The one chosen.
    Chosen,
    /// Windows' default is a game pad's sound card: this one instead.
    PadSkipped,
    /// The one chosen is not active: as `windows`.
    ChosenAway,
    /// The one chosen is not active and Windows' default is a pad's: this one instead.
    ChosenAwayPadSkipped,
}

impl Why {
    pub fn words(self) -> &'static str {
        match self {
            Why::Default => "Windows' default device",
            Why::Chosen => "the device chosen",
            Why::PadSkipped => "Windows' default is a game pad's own sound card, which is not taken while another device is active",
            Why::ChosenAway => "the device chosen is not active: Windows' default device",
            Why::ChosenAwayPadSkipped => "the device chosen is not active and Windows' default is a game pad's own sound card",
        }
    }
}

/// The device for the title among `active`, Windows' default being `default` and the one the
/// title was given last `last`. `None`: what Windows says (no default, or one not listed).
/// Pure.
pub fn choose(choice: &Choice, default: Option<&str>, active: &[Endpoint], last: Option<&str>) -> Option<(usize, Why)> {
    let at = |id: &str| active.iter().position(|e| e.id.eq_ignore_ascii_case(id));
    let mut away = false;
    if let Choice::Device(want) = choice {
        let w = want.to_ascii_lowercase();
        let found = at(want).or_else(|| active.iter().position(|e| e.name.to_ascii_lowercase().contains(&w)));
        if let Some(i) = found {
            return Some((i, Why::Chosen));
        }
        away = true;
    }
    let default = at(default?)?;
    if *choice == Choice::WindowsAny || !active[default].pad {
        return Some((default, if away { Why::ChosenAway } else { Why::Default }));
    }
    let other = last.and_then(at).filter(|&i| !active[i].pad).or_else(|| active.iter().position(|e| !e.pad));
    Some(match other {
        Some(i) => (i, if away { Why::ChosenAwayPadSkipped } else { Why::PadSkipped }),
        // (The pad's is the only one: sound there is better than none.)
        None => (default, if away { Why::ChosenAway } else { Why::Default }),
    })
}

/// The layout used for `asked` on device `e`: itself if the device has its speakers.
pub fn layout_used(asked: Option<Layout>, e: &Endpoint) -> Option<Layout> {
    asked.filter(|&l| fits(l, e.channels, e.mask))
}

// What is chosen: 0 from the variable, else set by the menu.
static DEVICE: Mutex<Option<Choice>> = Mutex::new(None);
/// 0: from the variable; 1: auto; 2 and up: a [`Layout`]'s place in `ALL`, plus 2.
static LAYOUT: AtomicU8 = AtomicU8::new(0);
/// The id of the device the title was given last.
static LAST: Mutex<Option<String>> = Mutex::new(None);
/// The layout the title's next opening uses: 0 its own rule, else a title's index plus 1.
static USED: AtomicU32 = AtomicU32::new(0);
/// A choice changed: the title is to open its output again.
static CHANGED: AtomicBool = AtomicBool::new(false);
static STATUS: Mutex<Option<Status>> = Mutex::new(None);
static HOOK: OnceLock<(usize, &'static AudioOutput)> = OnceLock::new();
static REAL_CREATE: AtomicUsize = AtomicUsize::new(0);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn env_text(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// The device chosen: the menu's, else `LARP_AUDIO_DEVICE`'s, else `windows`.
pub fn device() -> Choice {
    lock(&DEVICE).clone().unwrap_or_else(|| env_text("LARP_AUDIO_DEVICE").map_or(Choice::Windows, |v| Choice::from_word(&v)))
}

/// The layout asked for: the menu's, else `LARP_AUDIO_LAYOUT`'s, else the title's own rule.
pub fn layout() -> Option<Layout> {
    match LAYOUT.load(Ordering::Acquire) {
        0 => {
            static ENV: OnceLock<Option<Layout>> = OnceLock::new();
            *ENV.get_or_init(|| {
                let text = env_text("LARP_AUDIO_LAYOUT")?;
                Layout::from_word(&text).unwrap_or_else(|| {
                    tracing::warn!(target: "larp_gpu::host", "audio: LARP_AUDIO_LAYOUT={text} is none of auto, stereo, 2.1, 5.1, 7.1; the title's own rule is used");
                    None
                })
            })
        }
        1 => None,
        n => Layout::ALL.get(n as usize - 2).copied(),
    }
}

/// The menu's device (`None`: none chosen there). The title opens its output again if it
/// is another than before.
pub fn set_device(word: Option<&str>) {
    let before = device();
    *lock(&DEVICE) = word.map(Choice::from_word);
    if device() != before {
        CHANGED.store(true, Ordering::Release);
    }
}

/// The menu's layout, as [`set_device`].
pub fn set_layout(word: Option<&str>) {
    let before = layout();
    let to = match word.map(Layout::from_word) {
        None | Some(None) => 0,
        Some(Some(None)) => 1,
        Some(Some(Some(l))) => 2 + Layout::ALL.iter().position(|a| *a == l).unwrap_or(0) as u8,
    };
    LAYOUT.store(to, Ordering::Release);
    if layout() != before {
        CHANGED.store(true, Ordering::Release);
    }
}

/// Whether a choice changed since the last call (the watch then asks the title to open its
/// output again).
pub(super) fn take_changed() -> bool {
    on() && CHANGED.swap(false, Ordering::AcqRel)
}

/// What the title's output was opened with last.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub device: Endpoint,
    pub why: Why,
    pub asked: Option<Layout>,
    pub used: Option<Layout>,
}

pub fn status() -> Option<Status> {
    lock(&STATUS).clone()
}

/// The title's speaker layout in use now (its index, title+0x9AB_3C74), where known.
pub fn title_layout() -> Option<u32> {
    let (base, o) = HOOK.get()?;
    // SAFETY: a dword of the title's data, in its mapped image.
    Some(unsafe { super::word(base + o.layout_active) }.load(Ordering::Relaxed))
}

#[repr(C)]
struct PropertyKey {
    id: GUID,
    pid: u32,
}

/// `PROPVARIANT`, as far as a string of it.
#[repr(C)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    pointer: *mut u16,
    rest: usize,
}

/// A NUL-ended UTF-16 string of at most `most` units.
///
/// # Safety
/// `p` is null or such a string.
unsafe fn wide(p: *const u16, most: usize) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the caller's string, read up to its end.
    unsafe {
        let length = (0..most).take_while(|&i| *p.add(i) != 0).count();
        Some(String::from_utf16_lossy(std::slice::from_raw_parts(p, length)))
    }
}

/// # Safety
/// `device` is an `IMMDevice`.
unsafe fn id_of(device: *mut c_void) -> Option<String> {
    let mut id: *mut u16 = std::ptr::null_mut();
    // SAFETY: IMMDevice::GetId, whose string is freed.
    unsafe {
        if super::windows_audio::method::<Get<*mut u16>>(device, 5)(device, &mut id) < 0 || id.is_null() {
            return None;
        }
        let text = wide(id, 512);
        CoTaskMemFree(id.cast());
        text
    }
}

/// # Safety
/// `device` is an `IMMDevice`.
unsafe fn name_of(device: *mut c_void) -> Option<String> {
    // SAFETY: IMMDevice::OpenPropertyStore (read), IPropertyStore::GetValue; a string's memory is freed.
    unsafe {
        let open: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 = super::windows_audio::method(device, 4);
        let store = Com::given(|p| open(device, 0, p))?;
        let mut value = Variant { kind: 0, reserved: [0; 3], pointer: std::ptr::null_mut(), rest: 0 };
        let get: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut Variant) -> i32 = store.method(5);
        if get(store.0, &NAME_KEY, &mut value) < 0 || value.kind != VT_LPWSTR {
            return None;
        }
        let text = wide(value.pointer, 512);
        CoTaskMemFree(value.pointer.cast());
        text
    }
}

/// The device's shared format: channels, speakers, rate and bits.
///
/// # Safety
/// `device` is an `IMMDevice`.
unsafe fn format_of(device: *mut c_void) -> Option<(u32, u32, u32, u32)> {
    // SAFETY: IMMDevice::Activate of an IAudioClient, as the title does, then its
    // GetMixFormat, whose block is read within its size and freed.
    unsafe {
        let activate: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32 =
            super::windows_audio::method(device, 3);
        let client = Com::given(|p| activate(device, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null(), p))?;
        let mut format: *mut u8 = std::ptr::null_mut();
        if client.method::<Get<*mut u8>>(8)(client.0, &mut format) < 0 || format.is_null() {
            return None;
        }
        let word = |at: usize| u32::from(format.add(at).cast::<u16>().read_unaligned());
        let (tag, channels, bits, extra) = (word(0), word(2), word(14), word(16));
        let rate = format.add(4).cast::<u32>().read_unaligned();
        let mask = if tag == u32::from(WAVE_FORMAT_EXTENSIBLE) && extra >= 22 { format.add(20).cast::<u32>().read_unaligned() } else { 0 };
        CoTaskMemFree(format.cast());
        Some((channels, mask, rate, bits))
    }
}

/// The active playback devices of `devices` (an `IMMDeviceEnumerator`), each with its object.
///
/// # Safety
/// `devices` is a live `IMMDeviceEnumerator` (Windows' own, not ours).
unsafe fn endpoints(devices: *mut c_void) -> Vec<(Com, Endpoint)> {
    let mut all = Vec::new();
    // SAFETY: EnumAudioEndpoints, then the collection's GetCount and Item.
    unsafe {
        let list: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32 = super::windows_audio::method(devices, 3);
        let Some(list) = Com::given(|p| list(devices, RENDER, ACTIVE, p)) else { return all };
        let mut count = 0u32;
        list.method::<Get<u32>>(3)(list.0, &mut count);
        let item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32 = list.method(4);
        for i in 0..count.min(64) {
            let Some(device) = Com::given(|p| item(list.0, i, p)) else { continue };
            let Some(id) = id_of(device.0) else { continue };
            let name = name_of(device.0).unwrap_or_default();
            let (channels, mask, rate, bits) = format_of(device.0).unwrap_or_default();
            all.push((device, Endpoint { pad: pad_name(&name), id, name, channels, mask, rate, bits }));
        }
    }
    all
}

/// # Safety
/// As [`endpoints`].
unsafe fn default_of(devices: *mut c_void) -> Option<String> {
    // SAFETY: GetDefaultAudioEndpoint, then the device's id.
    unsafe {
        let get: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 = super::windows_audio::method(devices, 4);
        let device = Com::given(|p| get(devices, RENDER, CONSOLE, p))?;
        id_of(device.0)
    }
}

/// The id of the device the title should have open now, for the watch's comparison; `None`:
/// Windows' default.
///
/// # Safety
/// As [`endpoints`].
pub(super) unsafe fn wanted_id(devices: *mut c_void) -> Option<String> {
    if !on() {
        return None;
    }
    // SAFETY: the caller's enumerator.
    let (active, default) = unsafe { (endpoints(devices), default_of(devices)) };
    let active: Vec<Endpoint> = active.into_iter().map(|(_, e)| e).collect();
    let last = lock(&LAST).clone();
    choose(&device(), default.as_deref(), &active, last.as_deref()).map(|(i, _)| active[i].id.clone())
}

/// The device for the title, Windows having given `given` (an `IMMDevice`, or null): another
/// to give in its place, or `None` for that one. The layout for its opening is set, and what
/// was picked is kept and told.
///
/// # Safety
/// `devices` as [`endpoints`]; `given` is null or a live `IMMDevice`.
unsafe fn pick(devices: *mut c_void, given: *mut c_void) -> Option<Com> {
    // (This opening takes what is chosen now: no other is owed for it.)
    CHANGED.store(false, Ordering::Release);
    // SAFETY: the caller's objects.
    let (mut active, default) = unsafe { (endpoints(devices), if given.is_null() { None } else { id_of(given) }) };
    let list: Vec<Endpoint> = active.iter().map(|(_, e)| e.clone()).collect();
    let last = lock(&LAST).clone();
    let Some((at, why)) = choose(&device(), default.as_deref(), &list, last.as_deref()) else {
        USED.store(0, Ordering::Release);
        return None;
    };
    let e = &list[at];
    let asked = layout();
    let used = layout_used(asked, e);
    USED.store(used.map_or(0, |l| l.index() + 1), Ordering::Release);
    if let (Some(l), Some((base, o))) = (used, HOOK.get()) {
        // SAFETY: the title's own dword, which its opening reads next, on this thread.
        unsafe { super::word(base + o.layout_wanted) }.store(l.index(), Ordering::Release);
    }
    *lock(&LAST) = Some(e.id.clone());
    let status = Status { device: e.clone(), why, asked, used };
    if lock(&STATUS).replace(status.clone()) != Some(status) {
        tracing::info!(
            target: "larp_gpu::host",
            device = %e.name,
            channels = e.channels,
            speakers = %format_args!("{:#x}", e.mask),
            rate = e.rate,
            bits = e.bits,
            layout = asked.map_or("auto", Layout::word),
            "audio: the title's sound output is opened on this device: {} (LARP_AUDIO_DEVICE, LARP_AUDIO_LAYOUT)",
            why.words()
        );
        if asked.is_some() && used.is_none() {
            tracing::warn!(
                target: "larp_gpu::host",
                layout = asked.map_or("auto", Layout::word),
                channels = e.channels,
                speakers = %format_args!("{:#x}", e.mask),
                "audio: the layout asked for is not used: the device's format in Windows has not its speakers, and the sound would only be folded down; the title's own rule stays (set the device's speakers in Windows' sound settings)"
            );
        }
    }
    let windows_own = default.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(&e.id));
    (!windows_own).then(|| active.swap_remove(at).0)
}

/// Our `IMMDeviceEnumerator` for the title: Windows' own behind it.
#[repr(C)]
struct Enumerator {
    table: &'static Methods,
    real: *mut c_void,
    refs: AtomicU32,
}

/// `IMMDeviceEnumerator`'s table of methods.
#[repr(C)]
struct Methods {
    query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32,
    add: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    list: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32,
    default: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32,
    device: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32,
    register: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
    unregister: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32,
}

static TABLE: Methods = Methods {
    query: e_query,
    add: e_add,
    release: e_release,
    list: e_list,
    default: e_default,
    device: e_device,
    register: e_notify::<6>,
    unregister: e_notify::<7>,
};

/// # Safety
/// `this` is an [`Enumerator`] of [`wrap`]'s.
unsafe fn real(this: *mut c_void) -> *mut c_void {
    // SAFETY: the caller's.
    unsafe { (*(this as *const Enumerator)).real }
}

unsafe extern "system" fn e_query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    // SAFETY: COM's own arguments; another interface is Windows' object's.
    unsafe {
        if !iid.is_null() && !out.is_null() && (same(&*iid, &IID_IUNKNOWN) || same(&*iid, &IID_IMM_DEVICE_ENUMERATOR)) {
            e_add(this);
            out.write(this);
            return 0;
        }
        let real = real(this);
        super::windows_audio::method::<unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32>(real, 0)(real, iid, out)
    }
}

unsafe extern "system" fn e_add(this: *mut c_void) -> u32 {
    // SAFETY: a live enumerator of ours.
    unsafe { (*(this as *const Enumerator)).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn e_release(this: *mut c_void) -> u32 {
    // SAFETY: a live enumerator of ours; at its last reference it ends, with Windows' own.
    unsafe {
        let left = (*(this as *const Enumerator)).refs.fetch_sub(1, Ordering::AcqRel) - 1;
        if left == 0 {
            let me = Box::from_raw(this as *mut Enumerator);
            drop(Com(me.real));
        }
        left
    }
}

unsafe extern "system" fn e_list(this: *mut c_void, flow: i32, states: u32, out: *mut *mut c_void) -> i32 {
    // SAFETY: EnumAudioEndpoints of Windows' own, with the caller's arguments.
    unsafe {
        let real = real(this);
        super::windows_audio::method::<unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32>(real, 3)(real, flow, states, out)
    }
}

unsafe extern "system" fn e_default(this: *mut c_void, flow: i32, role: i32, out: *mut *mut c_void) -> i32 {
    // SAFETY: GetDefaultAudioEndpoint of Windows' own, with the caller's arguments; the
    // device given in place of Windows' is one of the same enumerator's, with our reference.
    unsafe {
        let real = real(this);
        let hr = super::windows_audio::method::<unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32>(real, 4)(real, flow, role, out);
        if (flow, role) != (RENDER, CONSOLE) || out.is_null() {
            return hr;
        }
        let given = if hr >= 0 { *out } else { std::ptr::null_mut() };
        match pick(real, given) {
            Some(device) => {
                if !given.is_null() {
                    drop(Com(given));
                }
                out.write(device.into_raw());
                0
            }
            None => hr,
        }
    }
}

unsafe extern "system" fn e_device(this: *mut c_void, id: *const u16, out: *mut *mut c_void) -> i32 {
    // SAFETY: GetDevice of Windows' own.
    unsafe {
        let real = real(this);
        super::windows_audio::method::<unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut c_void) -> i32>(real, 5)(real, id, out)
    }
}

/// `RegisterEndpointNotificationCallback` (6) and its `Unregister` (7).
unsafe extern "system" fn e_notify<const SLOT: usize>(this: *mut c_void, client: *mut c_void) -> i32 {
    // SAFETY: the same method of Windows' own.
    unsafe {
        let real = real(this);
        super::windows_audio::method::<unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32>(real, SLOT)(real, client)
    }
}

/// Ours in front of `real` (an `IMMDeviceEnumerator`, whose reference it takes).
fn wrap(real: *mut c_void) -> *mut c_void {
    Box::into_raw(Box::new(Enumerator { table: &TABLE, real, refs: AtomicU32::new(1) })).cast()
}

type Create = unsafe extern "system" fn(*const GUID, *mut c_void, u32, *const GUID, *mut *mut c_void) -> i32;

/// What a title import of `symbol` from `dll`, the host's `real`, is bound to instead: ours
/// for `CoCreateInstance`.
pub(crate) fn instead(dll: &str, symbol: &ImportSymbol, real: usize) -> Option<usize> {
    let dll = dll.to_ascii_lowercase();
    let com = dll.starts_with("api-ms-win-core-com-") || dll.starts_with("ole32") || dll.starts_with("combase");
    if !com || !matches!(symbol, ImportSymbol::Name { name, .. } if name == "CoCreateInstance") || !on() {
        return None;
    }
    REAL_CREATE.store(real, Ordering::Release);
    Some(create as *const () as usize)
}

unsafe extern "system" fn create(class: *const GUID, outer: *mut c_void, context: u32, iid: *const GUID, out: *mut *mut c_void) -> i32 {
    // SAFETY: the host's `CoCreateInstance`, stored before this was bound, and its caller's
    // arguments; the enumerator it made is kept behind ours.
    unsafe {
        let real: Create = std::mem::transmute(REAL_CREATE.load(Ordering::Acquire));
        let hr = real(class, outer, context, iid, out);
        let ours = hr >= 0
            && !class.is_null()
            && !iid.is_null()
            && !out.is_null()
            && !(*out).is_null()
            && same(&*class, &CLSID_MM_DEVICE_ENUMERATOR)
            && same(&*iid, &IID_IMM_DEVICE_ENUMERATOR);
        if ours {
            out.write(wrap(*out));
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(
                    target: "larp_gpu::host",
                    device = ?device(),
                    layout = layout().map_or("auto", Layout::word),
                    "audio: the title's playback device and speaker layout are chosen here (LARP_AUDIO_DEVICE, LARP_AUDIO_LAYOUT; LARP_AUDIO_ROUTE=0: Windows' default, the title's own layout)"
                );
            });
        }
        hr
    }
}

/// In place of the title's call of its layout's setter in the stream manager's opening (its
/// own rule's pick in `mode`): the layout chosen, if one is used for this opening.
extern "system" fn set_layout_for_title(mode: u32) {
    let Some((base, o)) = HOOK.get() else { return };
    let mode = match USED.load(Ordering::Acquire) {
        0 => mode,
        n => n - 1,
    };
    // SAFETY: the title's own setter (one argument, in ecx), which the call was to.
    unsafe {
        let setter: extern "system" fn(u32) = std::mem::transmute(base + o.layout_setter);
        setter(mode);
    }
}

/// Puts [`set_layout_for_title`] in the title's opening at `base`. Call before the title runs.
pub(super) fn install(base: usize, o: &'static AudioOutput) {
    if !on() {
        tracing::info!(target: "larp_gpu::host", "audio: the title opens Windows' default playback device with its own layout (LARP_AUDIO_ROUTE=0)");
        return;
    }
    let Ok(bytes) = <&[u8; 5]>::try_from(o.layout_set.bytes) else { return };
    // SAFETY: the table is for this exact image (its hash), mapped at `base`; `call_site`
    // compares the call's bytes; ours has the setter's signature; no title code runs yet.
    match unsafe { larp_loader::call_site(base + o.layout_set.rva, bytes, set_layout_for_title as *const () as usize) } {
        Ok(()) => {
            let _ = HOOK.set((base, o));
        }
        Err(e) => tracing::warn!(
            target: "larp_gpu::host",
            "audio: the title's layout at title+{:#x} not changed ({e:?}): LARP_AUDIO_LAYOUT and audio_layout do nothing",
            o.layout_set.rva
        ),
    }
}

/// The active playback devices, for the menu's list: read from Windows at most every two
/// seconds.
pub fn devices() -> Vec<Endpoint> {
    static SEEN: Mutex<Option<(Instant, Vec<Endpoint>)>> = Mutex::new(None);
    let mut seen = lock(&SEEN);
    if let Some((at, list)) = seen.as_ref()
        && at.elapsed().as_millis() < 2_000
    {
        return list.clone();
    }
    let list = read_devices();
    *seen = Some((Instant::now(), list.clone()));
    list
}

fn read_devices() -> Vec<Endpoint> {
    thread_local! {
        static COM: () = {
            // SAFETY: COM on this thread, for the enumerator made below.
            unsafe { CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32) };
        };
    }
    COM.with(|_| ());
    // SAFETY: the enumerator's documented creation; Windows' own, used on this thread.
    unsafe {
        let Some(devices) = Com::given(|p| CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, p)) else {
            return Vec::new();
        };
        endpoints(devices.0).into_iter().map(|(_, e)| e).collect()
    }
}

/// How a device chosen (its id, or a part of its name) is shown: its name while it is active.
pub fn device_label(word: &str) -> String {
    let w = word.to_ascii_lowercase();
    let list = devices();
    list.iter()
        .find(|e| e.id.eq_ignore_ascii_case(word))
        .or_else(|| list.iter().find(|e| e.name.to_ascii_lowercase().contains(&w)))
        .map_or_else(|| word.to_owned(), |e| e.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(id: &str, name: &str) -> Endpoint {
        Endpoint { id: id.into(), name: name.into(), pad: pad_name(name), channels: 2, mask: 0x3, rate: 48_000, bits: 32 }
    }

    const HEADSET: &str = "{0.0.0.00000000}.{49d228d3-cbbc-43db-8529-ccbcdf278eae}";
    const PAD: &str = "{0.0.0.00000000}.{dc5f7a15-fdbb-4e8f-8abf-27f212a2b007}";
    const TV: &str = "{0.0.0.00000000}.{41a35e0e-9982-4674-97d6-2cf4b863c1a0}";

    fn headset() -> Endpoint {
        dev(HEADSET, "Fone de ouvido do headset (CORSAIR VIRTUOSO MAX WIRELESS FOR XBOX Gaming Headset)")
    }
    fn pad() -> Endpoint {
        dev(PAD, "Alto-falantes (2- DualSense Wireless Controller)")
    }
    fn tv() -> Endpoint {
        dev(TV, "LG TV (NVIDIA High Definition Audio)")
    }

    /// The names Windows gave on the owner's PC (its `AudioEndpoint` devices, 22/12).
    #[test]
    fn a_pads_sound_card_is_told_by_its_name() {
        assert!(pad_name("Alto-falantes (2- DualSense Wireless Controller)"));
        assert!(pad_name("Alto-falantes (DualSense Wireless Controller)"));
        assert!(pad_name("Speakers (Wireless Controller)"));
        assert!(pad_name("Speakers (DualSense Edge Wireless Controller)"));
        assert!(!pad_name("Fone de ouvido do headset (CORSAIR VIRTUOSO MAX WIRELESS FOR XBOX Gaming Headset)"));
        assert!(!pad_name("Alto-falantes (Realtek(R) Audio)"));
        assert!(!pad_name("Speakers (NVIDIA Broadcast)"));
        assert!(!pad_name("Alto-falantes (Bose LJ)"));
    }

    /// The owner's test of 21/12, 22:46:45: playing on the headset, the DualSense is plugged
    /// in by USB and Windows makes its sound card the default. The title stays on the
    /// headset; and when the cable comes out, it is on Windows' default again, the same one.
    #[test]
    fn the_pad_plugged_in_by_usb_does_not_take_the_games_sound() {
        let c = Choice::Windows;
        let before = [headset()];
        assert_eq!(choose(&c, Some(HEADSET), &before, None), Some((0, Why::Default)));
        let plugged = [pad(), headset()];
        assert_eq!(choose(&c, Some(PAD), &plugged, Some(HEADSET)), Some((1, Why::PadSkipped)));
        // (Windows' ids differ in case between its calls.)
        assert_eq!(choose(&c, Some(&PAD.to_ascii_uppercase()), &plugged, Some(&HEADSET.to_ascii_uppercase())), Some((1, Why::PadSkipped)));
        assert_eq!(choose(&c, Some(HEADSET), &before, Some(HEADSET)), Some((0, Why::Default)));
        // As before this: the pad takes it.
        assert_eq!(choose(&Choice::WindowsAny, Some(PAD), &plugged, Some(HEADSET)), Some((0, Why::Default)));
    }

    #[test]
    fn windows_default_is_followed_when_it_is_no_pad() {
        let c = Choice::Windows;
        let both = [headset(), tv()];
        assert_eq!(choose(&c, Some(TV), &both, Some(HEADSET)), Some((1, Why::Default)), "a change of the default is followed");
        assert_eq!(choose(&c, Some(HEADSET), &both, Some(TV)), Some((0, Why::Default)));
        assert_eq!(choose(&c, None, &both, Some(TV)), None, "no default: Windows' own answer");
        assert_eq!(choose(&c, Some("{gone}"), &both, None), None, "a default that is not listed: Windows' own answer");
        assert_eq!(choose(&c, Some(HEADSET), &[], None), None);
    }

    #[test]
    fn a_pad_alone_is_better_than_no_sound() {
        let only = [pad()];
        assert_eq!(choose(&Choice::Windows, Some(PAD), &only, Some(HEADSET)), Some((0, Why::Default)));
        // The game started with the pad as the default: the first other device.
        let three = [pad(), tv(), headset()];
        assert_eq!(choose(&Choice::Windows, Some(PAD), &three, None), Some((1, Why::PadSkipped)));
        // The one before is gone too.
        assert_eq!(choose(&Choice::Windows, Some(PAD), &[pad(), tv()], Some(HEADSET)), Some((1, Why::PadSkipped)));
    }

    #[test]
    fn a_device_chosen_is_opened_while_it_is_active() {
        let all = [headset(), tv(), pad()];
        let by_id = Choice::Device(TV.to_ascii_uppercase());
        assert_eq!(choose(&by_id, Some(HEADSET), &all, Some(HEADSET)), Some((1, Why::Chosen)));
        let by_name = Choice::Device("corsair".into());
        assert_eq!(choose(&by_name, Some(TV), &all, None), Some((0, Why::Chosen)));
        // A pad chosen by name is taken: the player asked for it.
        assert_eq!(choose(&Choice::Device("dualsense".into()), Some(HEADSET), &all, None), Some((2, Why::Chosen)));
        // Unplugged: as `windows`, and back when it returns.
        let without = [headset(), pad()];
        assert_eq!(choose(&by_id, Some(HEADSET), &without, Some(TV)), Some((0, Why::ChosenAway)));
        assert_eq!(choose(&by_id, Some(PAD), &without, Some(TV)), Some((0, Why::ChosenAwayPadSkipped)));
        assert_eq!(choose(&by_id, Some(HEADSET), &all, Some(HEADSET)), Some((1, Why::Chosen)));
    }

    #[test]
    fn the_words_of_a_choice() {
        assert_eq!(Choice::from_word(" Windows "), Choice::Windows);
        assert_eq!(Choice::from_word("default"), Choice::Windows);
        assert_eq!(Choice::from_word("windows_any"), Choice::WindowsAny);
        assert_eq!(Choice::from_word(TV), Choice::Device(TV.into()));
        assert_eq!(Layout::from_word("auto"), Some(None));
        assert_eq!(Layout::from_word(" 5.1 "), Some(Some(Layout::FiveOne)));
        assert_eq!(Layout::from_word("Stereo"), Some(Some(Layout::Stereo)));
        assert_eq!(Layout::from_word("9.1"), None);
        for l in Layout::ALL {
            assert_eq!(Layout::from_word(l.word()), Some(Some(l)));
            assert_eq!(Layout::from_index(l.index()), Some(l));
        }
    }

    /// The title's own layouts: the indexes of ours are those whose channels its table says.
    #[test]
    fn the_layouts_are_the_titles_own() {
        assert_eq!(TITLE_CHANNELS[Layout::Stereo.index() as usize], 2);
        assert_eq!(TITLE_CHANNELS[Layout::TwoOne.index() as usize], 3);
        assert_eq!(TITLE_CHANNELS[Layout::FiveOne.index() as usize], 6);
        assert_eq!(TITLE_CHANNELS[Layout::SevenOne.index() as usize], 8);
        for (i, name) in (0..13).map(|i| (i, title_layout_name(i))) {
            // (The speakers a name counts: "7.1.4" is 12.)
            let speakers: u32 = name.split('.').map(|n| n.parse::<u32>().unwrap()).sum();
            assert_eq!(speakers, TITLE_CHANNELS[i as usize], "{name}");
        }
    }

    /// The title's own rule, as read at title+0x1E7_F781.
    #[test]
    fn the_titles_own_rule() {
        assert_eq!(title_rule(2, false), 0, "stereo speakers");
        assert_eq!(title_rule(6, false), 3, "5.1");
        assert_eq!(title_rule(8, false), 10, "7.1 speakers get 7.1.4");
        assert_eq!(title_rule(3, false), 10, "a 2.1 device gets 7.1.4, folded down by Windows");
        assert_eq!(title_rule(4, false), 10, "and so does the DualSense's four-channel sound card");
        assert_eq!(title_rule(12, false), 10, "a format not read counts as 12");
        assert_eq!(title_rule(2, true), 0, "headphones");
        assert_eq!(title_rule(6, true), 0);
        assert_eq!(title_rule(8, true), 10);
    }

    /// A layout is used only on a device that has its speakers: nothing is pretended.
    #[test]
    fn a_layout_needs_its_speakers() {
        const STEREO: u32 = 0x3;
        const QUAD: u32 = 0x33;
        const FIVE_ONE_BACK: u32 = 0x3F;
        const FIVE_ONE_SIDE: u32 = 0x60F;
        const SEVEN_ONE: u32 = 0x63F;
        let all = |channels, mask| Layout::ALL.map(|l| fits(l, channels, mask));
        assert_eq!(all(2, STEREO), [true, false, false, false]);
        assert_eq!(all(2, 0), [true, false, false, false], "a plain two-channel format");
        assert_eq!(all(4, QUAD), [true, false, false, false], "four channels without a subwoofer (the DualSense's card)");
        assert_eq!(all(3, 0xB), [true, true, false, false], "2.1");
        assert_eq!(all(6, FIVE_ONE_BACK), [true, true, true, false]);
        assert_eq!(all(6, FIVE_ONE_SIDE), [true, true, true, false]);
        assert_eq!(all(6, 0), [true, true, true, false]);
        assert_eq!(all(8, SEVEN_ONE), [true, true, true, true]);
        assert_eq!(all(0, 0), [true, false, false, false], "a format not read");
        let stereo = dev(HEADSET, "x");
        assert_eq!(layout_used(Some(Layout::FiveOne), &stereo), None);
        assert_eq!(layout_used(Some(Layout::Stereo), &stereo), Some(Layout::Stereo));
        assert_eq!(layout_used(None, &stereo), None);
        let surround = Endpoint { channels: 8, mask: SEVEN_ONE, ..stereo };
        assert_eq!(layout_used(Some(Layout::FiveOne), &surround), Some(Layout::FiveOne));
        assert_eq!(layout_used(Some(Layout::SevenOne), &surround), Some(Layout::SevenOne));
    }

    /// Our enumerator in front of a made-up one: every call goes on to it, and it ends with
    /// ours.
    #[test]
    fn our_enumerator_forwards_and_ends_with_windows_own() {
        static CALLS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        unsafe extern "system" fn q(_: *mut c_void, _: *const GUID, out: *mut *mut c_void) -> i32 {
            lock(&CALLS).push("query");
            unsafe { out.write(std::ptr::null_mut()) };
            0x8000_4002_u32 as i32
        }
        unsafe extern "system" fn add(_: *mut c_void) -> u32 {
            2
        }
        unsafe extern "system" fn release(_: *mut c_void) -> u32 {
            lock(&CALLS).push("release");
            0
        }
        unsafe extern "system" fn list(_: *mut c_void, _: i32, _: u32, _: *mut *mut c_void) -> i32 {
            lock(&CALLS).push("list");
            7
        }
        unsafe extern "system" fn default(_: *mut c_void, _: i32, _: i32, _: *mut *mut c_void) -> i32 {
            lock(&CALLS).push("default");
            0x8007_0490_u32 as i32
        }
        unsafe extern "system" fn device(_: *mut c_void, _: *const u16, _: *mut *mut c_void) -> i32 {
            lock(&CALLS).push("device");
            9
        }
        unsafe extern "system" fn register(_: *mut c_void, _: *mut c_void) -> i32 {
            lock(&CALLS).push("register");
            11
        }
        unsafe extern "system" fn unregister(_: *mut c_void, _: *mut c_void) -> i32 {
            lock(&CALLS).push("unregister");
            12
        }
        let table: [usize; 8] = [
            q as *const () as usize,
            add as *const () as usize,
            release as *const () as usize,
            list as *const () as usize,
            default as *const () as usize,
            device as *const () as usize,
            register as *const () as usize,
            unregister as *const () as usize,
        ];
        let object = &raw const table;
        let ours = wrap(&raw const object as *mut c_void);
        let mut out: *mut c_void = std::ptr::null_mut();
        // SAFETY: our enumerator's own table, called as COM does.
        unsafe {
            assert_eq!(e_query(ours, &IID_IMM_DEVICE_ENUMERATOR, &mut out), 0);
            assert_eq!(out, ours, "its own interface is itself");
            assert_eq!(e_release(ours), 1);
            assert_eq!(e_query(ours, &IID_IAUDIO_CLIENT, &mut out), 0x8000_4002_u32 as i32);
            assert_eq!(e_list(ours, 0, 1, &mut out), 7);
            // The capture side is Windows' own answer, and so is a failure.
            assert_eq!(e_default(ours, 1, 0, &mut out), 0x8007_0490_u32 as i32);
            assert_eq!(e_device(ours, std::ptr::null(), &mut out), 9);
            assert_eq!(e_notify::<6>(ours, std::ptr::null_mut()), 11);
            assert_eq!(e_notify::<7>(ours, std::ptr::null_mut()), 12);
            assert_eq!(e_release(ours), 0);
        }
        assert_eq!(*lock(&CALLS), ["query", "list", "default", "device", "register", "unregister", "release"]);
    }

    #[test]
    fn only_the_titles_cocreateinstance_is_taken() {
        let name = |n: &str| ImportSymbol::Name { hint: 0, name: n.into() };
        // (Off in these tests, as every switch that changes the title: nothing is bound.)
        assert_eq!(instead("api-ms-win-core-com-l1-1-0.dll", &name("CoCreateInstance"), 0x1234), None);
        assert_eq!(instead("api-ms-win-core-com-l1-1-0.dll", &name("CoTaskMemFree"), 0x1234), None);
        assert_eq!(instead("kernel32.dll", &name("CoCreateInstance"), 0x1234), None);
    }

    /// The call of the layout's setter in the stream manager's opening, as the table has it.
    #[test]
    fn the_build_has_the_layouts_call() {
        let o = &larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
            .and_then(|h| h.audio_mix_unlock.as_ref())
            .expect("the build's entry")
            .output;
        let s = &o.layout_set;
        assert_eq!(s.bytes.len(), 5);
        assert_eq!(s.bytes[0], 0xE8);
        let rel = i32::from_le_bytes(s.bytes[1..5].try_into().unwrap());
        assert_eq!((s.rva as i64 + 5 + rel as i64) as usize, o.layout_setter, "title+{:#x} calls the setter", s.rva);
        assert_eq!(o.layout_wanted % 4, 0);
        assert_eq!(o.layout_active + 4, o.layout_wanted);
    }

    /// The same, read in the title's image when it is on this PC: the call's bytes, the
    /// setter's first instruction (`cmp [wanted], ecx`), the table of channels, and that the
    /// opening reads the wanted layout right after the call's block.
    #[test]
    #[ignore = "needs the title's executable (LARP_TITLE_EXE)"]
    fn the_layouts_call_in_the_image() {
        let path = std::env::var("LARP_TITLE_EXE").unwrap_or_else(|_| "X:/favela/mini game/game_scarlett_master.exe".into());
        let d = std::fs::read(path).expect("the title's executable");
        let u32_at = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap()) as usize;
        let pe = u32_at(0x3C);
        let sections = u16::from_le_bytes(d[pe + 6..pe + 8].try_into().unwrap()) as usize;
        let first = pe + 24 + u16::from_le_bytes(d[pe + 20..pe + 22].try_into().unwrap()) as usize;
        let file = |rva: usize| {
            (0..sections)
                .map(|i| first + 40 * i)
                .find_map(|s| {
                    let (size, va, raw) = (u32_at(s + 16), u32_at(s + 12), u32_at(s + 20));
                    (va..va + size).contains(&rva).then(|| raw + rva - va)
                })
                .expect("in a section's file part")
        };
        let o = &larp_game::hooks::hooks("b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93")
            .and_then(|h| h.audio_mix_unlock.as_ref())
            .expect("the build's entry")
            .output;
        let call = file(o.layout_set.rva);
        assert_eq!(&d[call..call + 5], o.layout_set.bytes);
        // cmp dword [rip+rel], ecx
        let setter = file(o.layout_setter);
        assert_eq!(&d[setter..setter + 2], [0x39, 0x0D]);
        let rel = i32::from_le_bytes(d[setter + 2..setter + 6].try_into().unwrap());
        assert_eq!((o.layout_setter as i64 + 6 + rel as i64) as usize, o.layout_wanted);
        let table = file(0x65F_44D0);
        let channels: Vec<u32> = (0..13).map(|i| u32_at(table + 4 * i) as u32).collect();
        assert_eq!(channels, TITLE_CHANNELS);
        // mov r15d, [rip+rel]: the layout the opening builds its channels from.
        let read = file(0x1E7_F7DD);
        assert_eq!(&d[read..read + 3], [0x44, 0x8B, 0x3D]);
        let rel = i32::from_le_bytes(d[read + 3..read + 7].try_into().unwrap());
        assert_eq!((0x1E7_F7DD_i64 + 7 + rel as i64) as usize, o.layout_wanted);
    }

    /// Windows' side on this PC: the active playback devices with their formats, and the one
    /// the title would be given. Nothing is opened or played.
    #[test]
    #[ignore = "needs a playback device"]
    fn the_devices_of_this_pc_are_read() {
        let list = read_devices();
        for e in &list {
            eprintln!("{e:?} fits: {:?}", Layout::ALL.map(|l| (l.word(), fits(l, e.channels, e.mask))));
        }
        assert!(!list.is_empty(), "an active playback device");
        assert!(list.iter().all(|e| !e.id.is_empty() && e.channels > 0 && e.rate > 0));
        // SAFETY: Windows' own enumerator, on this thread.
        unsafe {
            let devices = Com::given(|p| CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, p)).expect("the enumerator");
            let default = default_of(devices.0).expect("a default device");
            let (at, why) = choose(&Choice::Windows, Some(&default), &list, None).expect("one is picked");
            eprintln!("default {default}; the title gets {} ({why:?})", list[at].name);
            assert!(why == Why::PadSkipped || list[at].id.eq_ignore_ascii_case(&default));
            // Through our enumerator, as the title asks: Windows' own device when it is the pick.
            let ours = wrap(devices.into_raw());
            let mut out: *mut c_void = std::ptr::null_mut();
            assert!(e_default(ours, RENDER, CONSOLE, &mut out) >= 0);
            let got = Com(out);
            assert!(id_of(got.0).expect("its id").eq_ignore_ascii_case(&list[at].id));
            assert_eq!(e_release(ours), 0);
        }
        let told = status().expect("what was opened is kept");
        eprintln!("{told:?}");
        assert!(told.device.id.eq_ignore_ascii_case(lock(&LAST).as_deref().unwrap_or_default()));
    }

    /// The format of the title's own mix, asked of Windows as the title does (title+0x1E7_F65F
    /// on: `ISpatialAudioClient` of the device, its first object format): one channel of
    /// 32-bit floats at 48 kHz, whatever the device's own format. Nothing is opened or played.
    #[test]
    #[ignore = "needs a playback device"]
    fn the_format_of_the_titles_mix_on_this_pc() {
        const IID_ISPATIAL_AUDIO_CLIENT: GUID = GUID::from_u128(0xbbf8e066_aaaa_49be_9a4d_fd2a858ea27f);
        // (COM on this thread, and the device's own format beside.)
        for e in read_devices() {
            eprintln!("device: {} ({} channels, speakers {:#x}, {} Hz, {} bits)", e.name, e.channels, e.mask, e.rate, e.bits);
        }
        // SAFETY: Windows' own objects, by their documented tables; a format's block is the
        // enumerator's, read while it lives.
        unsafe {
            let devices = Com::given(|p| CoCreateInstance(&CLSID_MM_DEVICE_ENUMERATOR, std::ptr::null_mut(), CLSCTX_ALL, &IID_IMM_DEVICE_ENUMERATOR, p)).expect("the enumerator");
            let get: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32 = devices.method(4);
            let device = Com::given(|p| get(devices.0, RENDER, CONSOLE, p)).expect("a default device");
            let activate: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32 = device.method(3);
            let spatial = Com::given(|p| activate(device.0, &IID_ISPATIAL_AUDIO_CLIENT, CLSCTX_ALL, std::ptr::null(), p)).expect("ISpatialAudioClient");
            let formats = Com::given(|p| spatial.method::<Get<*mut c_void>>(6)(spatial.0, p)).expect("its object formats");
            let mut count = 0u32;
            formats.method::<Get<u32>>(3)(formats.0, &mut count);
            assert!(count > 0, "an object format");
            let format_at: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32 = formats.method(4);
            let most: unsafe extern "system" fn(*mut c_void, *const u8, *mut u32) -> i32 = spatial.method(7);
            let mut all = Vec::new();
            for i in 0..count {
                let mut f: *mut u8 = std::ptr::null_mut();
                assert!(format_at(formats.0, i, &mut f) >= 0 && !f.is_null());
                let word = |at: usize| u32::from(f.add(at).cast::<u16>().read_unaligned());
                let rate = f.add(4).cast::<u32>().read_unaligned();
                let mut frames = 0u32;
                most(spatial.0, f, &mut frames);
                eprintln!("object format {i}: tag {:#x}, {} channel(s), {rate} Hz, {} bits; at most {frames} frames a period", word(0), word(2), word(14));
                all.push((word(2), rate, word(14)));
            }
            let mut native = 0u32;
            spatial.method::<Get<u32>>(4)(spatial.0, &mut native);
            eprintln!("static objects native to the device now: {native:#x}");
            assert_eq!(all[0], (1, 48_000, 32), "the title takes the first");
        }
    }
}
