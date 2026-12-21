//! What the PC uses while the benchmark runs (FAVELA 20/12): once a second,
//! on the benchmark's own thread, the processor (the process's share and the
//! whole PC's), the card, the memories and, with an NVIDIA card, its
//! temperature by NVIDIA's own library from the system's folder. A scene
//! keeps the mean and the most of each ([`Usage`]); what cannot be read is
//! `null`, never 0. And what the PC is ([`system_json`]).

use std::time::{Duration, Instant};

use larp_gpu::achievements::json::quote;
use larp_gpu::bench as rec;
use windows_sys::Win32::Foundation::FILETIME;

/// One second's reading, each in the unit its name in the result says.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub cpu_pct: Option<f64>,
    pub cpu_system_pct: Option<f64>,
    pub card_pct: Option<f64>,
    pub ram_mb: Option<f64>,
    pub ram_system_mb: Option<f64>,
    pub vram_mb: Option<f64>,
    pub vram_budget_mb: Option<f64>,
    pub vram_shared_mb: Option<f64>,
    pub temperature_c: Option<f64>,
    /// Real frames a second since the reading before.
    pub fps: Option<f64>,
    /// What limited them ([`rec::limited_by`]).
    pub limit: Option<&'static str>,
}

impl Reading {
    /// The result's names, in its order, with their values.
    fn fields(&self) -> [(&'static str, Option<f64>); 9] {
        [
            ("cpu_pct", self.cpu_pct),
            ("cpu_sistema_pct", self.cpu_system_pct),
            ("gpu_pct", self.card_pct),
            ("ram_mb", self.ram_mb),
            ("ram_sistema_mb", self.ram_system_mb),
            ("vram_mb", self.vram_mb),
            ("vram_orcamento_mb", self.vram_budget_mb),
            ("vram_compartilhada_mb", self.vram_shared_mb),
            ("gpu_temp_c", self.temperature_c),
        ]
    }
}

/// The readings of a stretch: of each field its sum, its most and how many there were.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage([(f64, f64, u32); 9]);

impl Usage {
    pub fn add(&mut self, r: &Reading) {
        for (slot, (_, v)) in self.0.iter_mut().zip(r.fields()) {
            if let Some(v) = v.filter(|v| v.is_finite()) {
                *slot = (slot.0 + v, if slot.2 == 0 { v } else { slot.1.max(v) }, slot.2 + 1);
            }
        }
    }

    /// Two stretches as one: every reading counts the same.
    pub fn join(&mut self, o: &Usage) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            if b.2 > 0 {
                *a = (a.0 + b.0, if a.2 == 0 { b.1 } else { a.1.max(b.1) }, a.2 + b.2);
            }
        }
    }

    /// The mean and the most of field `name`.
    pub fn of(&self, name: &str) -> Option<(f64, f64)> {
        let i = Reading::default().fields().iter().position(|f| f.0 == name)?;
        let (sum, most, n) = self.0[i];
        (n > 0).then(|| (sum / f64::from(n), most))
    }

    pub fn to_json(&self) -> String {
        let fields: Vec<String> = Reading::default()
            .fields()
            .iter()
            .zip(&self.0)
            .map(|((name, _), &(sum, most, n))| match n {
                0 => format!("\"{name}\":null"),
                _ => format!("\"{name}\":{{\"media\":{:.1},\"max\":{most:.1},\"amostras\":{n}}}", sum / f64::from(n)),
            })
            .collect();
        format!("{{{}}}", fields.join(","))
    }
}

/// The meters, with what the next reading is compared with.
pub struct Meters {
    last: Instant,
    process: Option<u64>,
    /// The whole PC's idle time and all its time.
    system: Option<[u64; 2]>,
    frames: u64,
    waited: u64,
    /// The most presents a second the sync interval lets through, if it holds them.
    pub pace: Option<f64>,
    cores: f64,
    thermometer: Option<Thermometer>,
}

fn ticks(t: FILETIME) -> u64 {
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}

const ZERO: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };

/// The process's kernel and user time, in units of 100 ns.
fn process_time() -> Option<u64> {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut made, mut ended, mut kernel, mut user) = (ZERO, ZERO, ZERO, ZERO);
    // SAFETY: our own process and four structures of ours.
    let ok = unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut ended, &mut kernel, &mut user) };
    (ok != 0).then(|| ticks(kernel) + ticks(user))
}

/// The PC's idle time and its whole time (the kernel's has the idle in it).
fn system_time() -> Option<[u64; 2]> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTimes(idle: *mut FILETIME, kernel: *mut FILETIME, user: *mut FILETIME) -> i32;
    }
    let (mut idle, mut kernel, mut user) = (ZERO, ZERO, ZERO);
    // SAFETY: three structures of ours.
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    (ok != 0).then(|| [ticks(idle), ticks(kernel) + ticks(user)])
}

/// The PC's memory: all of it and what is free, bytes.
fn system_memory() -> Option<[u64; 2]> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: a structure of ours with its size in it.
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then_some([m.ullTotalPhys, m.ullAvailPhys])
}

/// The share of `cores` processors that `time` (100 ns units) of work in `wall` is, in %.
fn share_of(time: u64, wall: Duration, cores: f64) -> Option<f64> {
    let wall = wall.as_secs_f64() * cores;
    (wall > 0.0).then(|| (time as f64 * 1e-7 / wall * 100.0).clamp(0.0, 100.0))
}

/// The share of the PC's time that was not idle between two looks, in %.
fn busy_of([idle0, all0]: [u64; 2], [idle1, all1]: [u64; 2]) -> Option<f64> {
    let all = all1.saturating_sub(all0);
    (all > 0).then(|| 100.0 * (1.0 - idle1.saturating_sub(idle0).min(all) as f64 / all as f64))
}

const MB: f64 = 1_048_576.0;

impl Meters {
    pub fn new() -> Meters {
        Meters {
            last: Instant::now(),
            process: process_time(),
            system: system_time(),
            frames: rec::presented(),
            waited: rec::waited_us(),
            pace: None,
            cores: std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64),
            thermometer: None,
        }
    }

    /// A second went by since the last reading.
    pub fn due(&self) -> bool {
        self.last.elapsed() >= Duration::from_millis(990)
    }

    /// What is in use since the last reading (or the last [`Meters::restart`]).
    pub fn read(&mut self) -> Reading {
        let wall = self.last.elapsed();
        let (process, system, frames) = (process_time(), system_time(), rec::presented());
        let used = rec::in_use();
        let memory = system_memory();
        let mb = |b: u64| b as f64 / MB;
        let thermometer = self.thermometer.get_or_insert_with(Thermometer::open);
        let fps = (wall.as_secs_f64() > 0.0).then(|| frames.saturating_sub(self.frames) as f64 / wall.as_secs_f64());
        let waited = rec::waited_us();
        let wait_share = waited.saturating_sub(self.waited) as f64 / (wall.as_secs_f64() * 1e6).max(1.0);
        let r = Reading {
            cpu_pct: process.zip(self.process).and_then(|(now, was)| share_of(now.saturating_sub(was), wall, self.cores)),
            cpu_system_pct: system.zip(self.system).and_then(|(now, was)| busy_of(was, now)),
            card_pct: used.card.map(f64::from),
            ram_mb: used.memory.map(mb),
            ram_system_mb: memory.map(|[all, free]| mb(all.saturating_sub(free))),
            vram_mb: used.video.map(|v| mb(v[0])),
            vram_budget_mb: used.video.map(|v| mb(v[1])),
            vram_shared_mb: used.video.map(|v| mb(v[2])),
            temperature_c: thermometer.read(),
            fps,
            limit: fps.filter(|f| *f > 0.0).and_then(|f| rec::limited_by(f, wait_share, self.pace)),
        };
        (self.last, self.process, self.system, self.frames, self.waited) = (Instant::now(), process, system, frames, waited);
        r
    }

    /// The next reading counts from now (a scene's first second has nothing of the second before).
    pub fn restart(&mut self) {
        (self.last, self.process, self.system, self.frames, self.waited) = (Instant::now(), process_time(), system_time(), rec::presented(), rec::waited_us());
    }
}

/// What limited a scene: what did so in three readings of five or more, else `misto`; none
/// without a reading.
pub fn limited(of: &[&'static str]) -> Option<&'static str> {
    let most = of.iter().copied().max_by_key(|w| of.iter().filter(|o| *o == w).count())?;
    let n = of.iter().filter(|o| **o == most).count();
    Some(if n * 5 >= of.len() * 3 { most } else { "misto" })
}

/// Whether how many there were, as looked at (seconds, count), stands still: over the last `over`
/// seconds it moved by a tenth of itself at most (a handful always counts as still). Pure.
pub fn steady(seen: &[(f64, u64)], over: f64) -> bool {
    let Some(&(now, _)) = seen.last() else { return false };
    if seen[0].0 > now - over {
        return false;
    }
    let late = || seen.iter().filter(|s| s.0 >= now - over).map(|s| s.1);
    let (least, most) = (late().min().unwrap_or(0), late().max().unwrap_or(0));
    most - least <= (most / 10).max(3)
}

/// NVIDIA's own library (`nvml.dll`, its driver puts it in the system's folder): the card's
/// temperature. Another card, or no such library: none.
struct Thermometer(Option<(usize, usize)>);

impl Thermometer {
    fn open() -> Thermometer {
        Thermometer(Self::find())
    }

    fn find() -> Option<(usize, usize)> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        let ids = rec::facts().ids;
        if ids[0] != 0x10DE {
            return None;
        }
        /// `nvmlPciInfo_t`: the old name of the place, three numbers, then the device and vendor.
        #[repr(C)]
        struct Place {
            old: [u8; 16],
            at: [u32; 3],
            device: u32,
            subsystem: u32,
            name: [u8; 32],
        }
        let file: Vec<u16> = "nvml.dll".encode_utf16().chain(Some(0)).collect();
        // SAFETY: the system's folder alone is searched; each function is called as NVIDIA's
        // header (`nvml.h`) declares it, with room of ours.
        unsafe {
            let library = LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if library.is_null() {
                return None;
            }
            let find = |name: &std::ffi::CStr| GetProcAddress(library, name.as_ptr().cast()).map(|f| f as usize);
            let init: extern "C" fn() -> i32 = std::mem::transmute(find(c"nvmlInit_v2")?);
            let count: extern "C" fn(*mut u32) -> i32 = std::mem::transmute(find(c"nvmlDeviceGetCount_v2")?);
            let device: extern "C" fn(u32, *mut usize) -> i32 = std::mem::transmute(find(c"nvmlDeviceGetHandleByIndex_v2")?);
            let place: extern "C" fn(usize, *mut Place) -> i32 = std::mem::transmute(find(c"nvmlDeviceGetPciInfo_v3")?);
            let temperature = find(c"nvmlDeviceGetTemperature")?;
            if init() != 0 {
                return None;
            }
            let mut n = 0;
            if count(&mut n) != 0 {
                return None;
            }
            // (The card the game is drawn on, by its own number: a PC may have two.)
            (0..n).find_map(|i| {
                let mut handle = 0;
                let mut p: Place = std::mem::zeroed();
                (device(i, &mut handle) == 0 && place(handle, &mut p) == 0 && p.device == ids[1] << 16 | ids[0]).then_some((handle, temperature))
            })
        }
    }

    fn read(&self) -> Option<f64> {
        let (handle, f) = self.0?;
        let mut t = 0u32;
        // SAFETY: the library's own function, kept loaded; sensor 0 is the card's.
        let read: extern "C" fn(usize, i32, *mut u32) -> i32 = unsafe { std::mem::transmute(f) };
        (read(handle, 0, &mut t) == 0 && (1..=150).contains(&t)).then_some(f64::from(t))
    }
}

/// A text of the registry's under the machine.
fn registry(key: &str, value: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (key, value) = (wide(key), wide(value));
    let mut text = [0u16; 256];
    let mut size = size_of_val(&text) as u32;
    // SAFETY: names ending in a zero and room of the size said.
    let ok = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut size) };
    (ok == 0).then(|| String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())]).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The processor's name as the system has it.
pub fn processor() -> Option<String> {
    registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").filter(|n| !n.is_empty())
}

/// The processor's cores (not its threads).
fn cores() -> Option<usize> {
    use windows_sys::Win32::System::SystemInformation::{GetLogicalProcessorInformation, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION};
    let mut size = 0u32;
    // SAFETY: asks how much room it needs, then fills that room.
    unsafe {
        GetLogicalProcessorInformation(std::ptr::null_mut(), &mut size);
        let n = size as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
        if n == 0 || n > 4096 {
            return None;
        }
        let mut all: Vec<SYSTEM_LOGICAL_PROCESSOR_INFORMATION> = Vec::with_capacity(n);
        if GetLogicalProcessorInformation(all.as_mut_ptr(), &mut size) == 0 {
            return None;
        }
        all.set_len(n.min(size as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>()));
        Some(all.iter().filter(|p| p.Relationship == RelationProcessorCore).count()).filter(|&c| c > 0)
    }
}

/// The PC's whole memory, MB.
pub fn memory_mb() -> Option<u64> {
    system_memory().map(|[all, _]| all >> 20)
}

fn word<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or("null".into(), |v| v.to_string())
}

/// The result's `sistema`. Nothing that names the PC or its user.
pub fn system_json(f: &rec::Facts) -> String {
    format!(
        "{{\"placa\":{},\"placa_ids\":[{},{}],\"vram_total_mb\":{},\"processador\":{},\"nucleos\":{},\"threads\":{},\"ram_total_mb\":{}}}",
        if f.card.is_empty() { "null".into() } else { quote(&f.card) },
        f.ids[0],
        f.ids[1],
        word(Some(f.card_memory >> 20).filter(|&m| m != 0)),
        processor().map_or("null".into(), |p| quote(&p)),
        word(cores()),
        word(std::thread::available_parallelism().ok()),
        word(memory_mb())
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_gpu::achievements::json::parse;

    #[test]
    fn a_stretch_keeps_the_mean_the_most_and_what_could_not_be_read() {
        let mut u = Usage::default();
        assert!(parse(&u.to_json()).is_some_and(|v| v.get("cpu_pct").is_some()));
        assert_eq!(u.of("cpu_pct"), None);
        for c in [40.0, 50.0, 60.0] {
            u.add(&Reading { cpu_pct: Some(c), vram_mb: Some(c * 100.0), card_pct: Some(f64::NAN), ..Reading::default() });
        }
        assert_eq!(u.of("cpu_pct"), Some((50.0, 60.0)));
        assert_eq!(u.of("gpu_pct"), None, "not a number is not a reading");
        let mut other = Usage::default();
        other.add(&Reading { cpu_pct: Some(90.0), ..Reading::default() });
        u.join(&other);
        assert_eq!(u.of("cpu_pct"), Some((60.0, 90.0)), "every reading counts the same");
        assert_eq!(u.of("vram_mb"), Some((5000.0, 6000.0)));
        let v = parse(&u.to_json()).expect("JSON");
        assert_eq!(v.get("cpu_pct").and_then(|c| c.get("amostras")).and_then(|n| n.as_f64()), Some(4.0));
        assert!(matches!(v.get("gpu_temp_c"), Some(larp_gpu::achievements::json::Value::Null)), "null, never 0");
    }

    #[test]
    fn the_shares_are_of_every_thread() {
        let s = Duration::from_secs(1);
        assert_eq!(share_of(12 * 10_000_000, s, 24.0), Some(50.0));
        assert_eq!(share_of(99 * 10_000_000, s, 24.0), Some(100.0));
        assert_eq!(share_of(1, Duration::ZERO, 24.0), None);
        assert_eq!(busy_of([0, 0], [25, 100]), Some(75.0));
        assert_eq!(busy_of([5, 9], [5, 9]), None);
    }

    #[test]
    fn a_scene_is_limited_by_what_limited_most_of_it() {
        assert_eq!(limited(&[]), None);
        assert_eq!(limited(&["gpu"; 20]), Some("gpu"));
        assert_eq!(limited(&["cpu", "cpu", "cpu", "gpu", "gpu"]), Some("cpu"));
        assert_eq!(limited(&["cpu", "gpu"]), Some("misto"));
    }

    #[test]
    fn a_crowd_is_steady_once_it_stops_growing() {
        let at = |n: &[u64]| n.iter().enumerate().map(|(i, &n)| (i as f64, n)).collect::<Vec<_>>();
        assert!(!steady(&[], 10.0));
        assert!(!steady(&at(&[100; 5]), 10.0), "not looked at for long enough");
        assert!(steady(&at(&[100; 12]), 10.0));
        assert!(steady(&at(&[0; 12]), 10.0));
        let growing: Vec<u64> = (0..20).map(|i| 27 + i * 8).collect();
        assert!(!steady(&at(&growing), 10.0), "27 to 180 people in 20 s");
        let settled: Vec<u64> = growing.iter().copied().chain([180, 185, 178, 182, 180, 181, 184, 179, 180, 182, 183]).collect();
        assert!(steady(&at(&settled), 10.0));
    }

    #[test]
    fn this_pc_is_read() {
        let mut m = Meters::new();
        std::thread::sleep(Duration::from_millis(60));
        let r = m.read();
        assert!(r.cpu_pct.is_some_and(|c| (0.0..=100.0).contains(&c)) && r.cpu_system_pct.is_some_and(|c| (0.0..=100.0).contains(&c)));
        assert!(r.ram_mb.is_some_and(|m| m > 1.0) && r.ram_system_mb.is_some_and(|m| m > 100.0));
        assert_eq!((r.vram_mb, r.temperature_c), (None, None), "no card made in a test");
        assert!(!m.due());
        let v = parse(&system_json(&rec::facts())).expect("JSON");
        assert!(v.get("threads").and_then(|t| t.as_f64()).is_some_and(|t| t >= 1.0));
        assert!(v.get("processador").and_then(|t| t.as_str()).is_some());
        assert!(v.get("nucleos").and_then(|t| t.as_f64()).is_some_and(|c| c >= 1.0));
    }
}
