//! The player's benchmark (FAVELA 20/12, `LARP_BENCH_PRODUTO=1`, the
//! launcher's button; the contract is in the project's notes): what makes
//! the route runner ([`super`]) fit for anyone's PC and data.
//!
//! - Its routes are inside this program ([`embedded`]): the same places, in
//!   the same order, for everyone; a file is never read.
//! - [`begin`], before any thread and before the title: the engineering
//!   switches are taken out of the environment, and the run is refused
//!   (code 43) unless the data folder is a copy beside the output folder,
//!   neither of them a folder of the player's ([`folders`]).
//! - The input is the benchmark's from the first poll to the end
//!   ([`locked`]): the pads, the keys and the mouse reach neither the title
//!   nor our own menus (`modules::gameinput`, `modules::lifecycle`).
//! - Alt+F4, the window's X and any other end asked for cancel
//!   ([`close_asked`]): the runner writes what it has and ends with 42. If it
//!   does not within [`ATTENDED`], or Alt+F4 comes again [`AGAIN`] later, the
//!   process is ended here, also with 42 ([`guard`]): what was measured by then is written as a
//!   cancelled run's first ([`terminate`]), so that a title that hangs loses nothing.

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// The routes inside the program: their name and their text.
const ROUTES: [(&str, &str); 5] = [
    (SHORT, include_str!("../../../../docs/bench/favela-curta.json")),
    (LONG, include_str!("../../../../docs/bench/favela-completa.json")),
    (SHORT_V3, include_str!("../../../../docs/bench/favela-curta-v3.json")),
    (LONG_V3, include_str!("../../../../docs/bench/favela-completa-v3.json")),
    (SPEED, include_str!("../../../../docs/bench/favela-velocidade-v1.json")),
];
/// The short route's name, and the long one's: the long one begins with the short one's scenes.
/// Version 2 (20/12): the motel, the gas station, the bay, the highway; kept as they were, so that
/// a result of theirs is compared with its own.
pub const SHORT: &str = "favela-curta";
pub const LONG: &str = "favela-completa";
/// Version 3 (22/12): the city as it is played, dense downtown, shops, a street at night, the
/// traffic, the beach and the country, with the camera moving and more than one angle of a place.
pub const SHORT_V3: &str = "favela-curta-v3";
pub const LONG_V3: &str = "favela-completa-v3";
/// The speed route (22/12, FAVELA 0.6.28): 8.5 km at 180 km/h, day and night by turns, on the camera
/// path of VIrage's `fast-drive` zone (GPL-3.0; docs/bench/gera-velocidade.py). On its own: neither a
/// short route nor a long one.
pub const SPEED: &str = "favela-velocidade-v1";
/// Each pair: the short route and the long one that begins with its scenes.
pub const PAIRS: [(&str, &str); 2] = [(SHORT, LONG), (SHORT_V3, LONG_V3)];

/// The route inside the program named `name`.
pub fn embedded(name: &str) -> Option<&'static str> {
    ROUTES.iter().find(|r| r.0 == name).map(|r| r.1)
}

/// The short route a long one begins with; none for a route that is not a long one.
pub fn short_of(long: &str) -> Option<&'static str> {
    PAIRS.iter().find(|p| p.1 == long).map(|p| p.0)
}

/// How many scenes a short route has (0: not one inside the program).
pub fn scenes_of(short: &str) -> usize {
    static COUNTS: std::sync::OnceLock<Vec<(&'static str, usize)>> = std::sync::OnceLock::new();
    let counts = COUNTS.get_or_init(|| {
        PAIRS.iter().map(|p| (p.0, embedded(p.0).and_then(|t| super::route::parse(t).ok()).map_or(0, |r| r.scenes.len()))).collect()
    });
    counts.iter().find(|c| c.0 == short).map_or(0, |c| c.1)
}

/// How many scenes the short route (version 2) has.
pub fn short_scenes() -> usize {
    scenes_of(SHORT)
}

/// What identifies a route's text: its SHA-256 without a mark at its start nor carriage returns
/// (a checkout with either line end gives the same).
pub fn fingerprint(text: &str) -> String {
    let plain: Vec<u8> = text.trim_start_matches('\u{feff}').bytes().filter(|&b| b != b'\r').collect();
    super::sha::hex(&plain)
}

/// This opening is the player's benchmark.
pub fn on() -> bool {
    larp_gpu::bench::product()
}

/// The input is the benchmark's: the title and our menus get none.
pub fn locked() -> bool {
    on()
}

/// The switches of our own measuring, taken out of the player's benchmark.
const ENGINEERING: [&str; 15] = [
    "LARP_BENCH_CONTINUAR",
    "LARP_BENCH_MODO",
    "LARP_BENCH_RESERVA",
    "LARP_BENCH_ROT",
    "LARP_BENCH_LOAD_SCENE",
    "LARP_BENCH_META_FPS",
    "LARP_BENCH_META_TOL",
    "LARP_BENCH_SEM_FOCO",
    "LARP_BENCH_CAMERA_S",
    "LARP_CARD_CLOCK",
    "LARP_MODS_PROVA",
    "LARP_INPUT_SCRIPT",
    "LARP_TRAINER",
    "LARP_SETTINGS_ADOPT",
    "LARP_PERF_OVERLAY",
];

/// And those that begin so: the captures, online play, and the DualSense's extras (its haptics
/// shake the pad by sound, past the rumble's lock, and its speaker's mixing is work only a PC
/// with that pad would do).
const FAMILIES: [&str; 9] = ["LARP_BENCH_ALTERNA", "LARP_PREVIEW_CAPTURE", "LARP_CARD_TIMES", "LARP_CAPTURE", "FAVELA_ONLINE", "LARP_DUALSENSE", "LARP_DS_", "LARP_HAPTICS", "LARP_SPEAKER"];

fn stripped(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    ENGINEERING.contains(&n.as_str()) || FAMILIES.iter().any(|p| n.starts_with(p))
}

/// Before any thread and before the title (`apps/larp` `main`): nothing unless [`on`]. The
/// engineering switches go, the start screen is answered, and a run that could touch the
/// player's own data ends here with [`super::FAILED`].
pub fn begin() {
    if !on() {
        return;
    }
    let gone: Vec<std::ffi::OsString> = std::env::vars_os().map(|(k, _)| k).filter(|k| stripped(&k.to_string_lossy())).collect();
    // SAFETY: the caller's promise: no other thread runs yet.
    unsafe {
        for k in &gone {
            std::env::remove_var(k);
        }
        std::env::set_var("LARP_AUTO_START", "1");
        std::env::set_var("LARP_PERF_OVERLAY", "0");
        // (No mod of the player's in the measure; no mark of a lost card in the player's folder.)
        std::env::set_var("LARP_NO_MODS", "1");
        std::env::set_var("LARP_D3D12_DRED", "0");
        // (The route fixes the crowd and the traffic over the title's own: the menu's share of
        // them is the same for everyone.)
        std::env::set_var("LARP_CROWD_DENSITY", "100%");
        std::env::set_var("LARP_TRAFFIC_DENSITY", "100%");
    }
    let path = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let (data, out) = (path("LARP_DATA_DIR"), path("LARP_BENCH_OUT"));
    // (Whoever starts it without saying where the photos and the restore points go: never into the
    // player's own folders, which are what they are without these.)
    if let Some(work) = out.as_deref().and_then(Path::parent) {
        for (k, folder) in [("FAVELA_FOTOS_DIR", "fotos"), ("FAVELA_PONTOS_DIR", "pontos")] {
            if path(k).is_none() {
                // SAFETY: as above.
                unsafe { std::env::set_var(k, work.join(folder)) };
            }
        }
    }
    let own = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let refused = match folders(data.as_deref(), out.as_deref(), own.as_deref()) {
        Err(why) => Some(("dados", why)),
        Ok(()) => {
            let route = std::env::var("LARP_BENCH_ROUTE").unwrap_or_default();
            embedded(route.trim()).is_none().then(|| ("rota", "a rota pedida nao e uma das embutidas no FAVELA".to_owned()))
        }
    };
    if let Some((code, why)) = refused {
        tracing::error!(target: "larp_gpu::host", "bench: refused: {why}");
        // (Written only where the launcher asked, and never into the data folder.)
        if code == "rota"
            && let Some(out) = out
        {
            unmeasured(&out, super::FAILED, code, &why);
        }
        std::process::exit(super::FAILED as i32);
    }
    tracing::info!(target: "larp_gpu::host", stripped = gone.len(), "bench: the player's benchmark: input locked, Alt+F4 cancels");
    let _ = std::thread::Builder::new().name("larp-bench-guard".into()).spawn(guard);
}

/// The least result: of a run that ended with `exit` before anything of it was measured.
fn least(exit: u32, code: &str, why: &str) -> String {
    use larp_gpu::achievements::json::quote;
    format!(
        "{{\"versao\":2,\"formato\":\"favela-bench-resultado\",\"rodada\":{},\"estado\":{},\"motivo\":{},\"motivo_codigo\":{},\"codigo_saida\":{exit},\"cenas\":[],\"validade\":{{\"comparavel\":false,\"impede\":[\"cena_nao_valida\"],\"ressalvas\":[]}}}}\n",
        quote(&round()),
        quote(super::state_of(exit)),
        quote(why),
        quote(code)
    )
}

/// [`least`], written as the run's last word.
fn unmeasured(out: &Path, exit: u32, code: &str, why: &str) {
    let _ = std::fs::create_dir_all(out);
    put(out, &least(exit, code, why), None);
}

/// Why a run the player cancelled ended.
pub const CANCELLED: &str = "cancelado pelo jogador (Alt+F4 ou fechar a janela)";

/// What is said if the process is ended by force.
struct Words {
    /// The run's last word is written: nothing is said over it.
    sealed: bool,
    /// What was measured so far, as a cancelled run's result.
    so_far: Option<String>,
}

static WORDS: Mutex<Words> = Mutex::new(Words { sealed: false, so_far: None });

/// Writes a result; whether it was written. `so_far`: the run goes on, and this is what is written
/// if it has to be ended by force; none: it is the run's last word.
pub fn put(out: &Path, text: &str, so_far: Option<String>) -> bool {
    let mut words = WORDS.lock().unwrap_or_else(|e| e.into_inner());
    words.sealed = so_far.is_none();
    words.so_far = so_far;
    super::write_result(out, text)
}

/// What is left to say by a process cancelled and ended by force. Pure.
fn last_words(words: &Words, cancelled: bool) -> Option<String> {
    (cancelled && !words.sealed).then(|| words.so_far.clone().unwrap_or_else(|| least(super::ABORTED, "cancelado", CANCELLED)))
}

/// `LARP_BENCH_RODADA`, if it is sixteen hexadecimal digits.
pub fn round() -> String {
    std::env::var("LARP_BENCH_RODADA").ok().map(|r| r.trim().to_ascii_lowercase()).filter(|r| r.len() == 16 && r.bytes().all(|b| b.is_ascii_hexdigit())).unwrap_or_default()
}

/// `p` without `.` and `..`, its words in small letters: to compare folders that may not exist.
fn plain(p: &Path) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                words.pop();
            }
            c => words.push(c.as_os_str().to_string_lossy().trim_start_matches(r"\\?\").to_lowercase()),
        }
    }
    words
}

/// Whether the two folders are the benchmark's own, else why not: both given and whole, beside
/// each other (the launcher's throwaway folder holds both, and a folder of the player's holds no
/// output of ours beside it), neither inside the other, and neither one a data folder of the
/// player's (the ones the launcher and the engine use by themselves under `own`, the user's
/// local folder).
fn folders(data: Option<&Path>, out: Option<&Path>, own: Option<&Path>) -> Result<(), String> {
    let data = data.ok_or("sem LARP_DATA_DIR: o benchmark so roda numa copia dos dados do jogador")?;
    let out = out.ok_or("sem LARP_BENCH_OUT: o benchmark nao tem onde gravar")?;
    if !data.is_absolute() || !out.is_absolute() {
        return Err("as pastas do benchmark precisam ser completas".into());
    }
    // (As they are and, where they exist, as the system resolves them: a link to the player's
    // folder is the player's folder.)
    let real = |p: &Path| std::fs::canonicalize(p).map_or_else(|_| plain(p), |p| plain(&p));
    // (Their names are the contract's: the player's own folder, wherever it is, is not called so.)
    for (d, o, own) in [
        (plain(data), plain(out), own.map(plain)),
        (real(data), real(out), own.map(real)),
    ] {
        if d == o || d.starts_with(&o) || o.starts_with(&d) {
            return Err("a pasta de dados e a de saida do benchmark sao a mesma, ou uma esta dentro da outra".into());
        }
        let parent = |p: &[String]| p.split_last().map(|(_, rest)| rest.to_vec());
        if parent(&d).is_none_or(|p| p.len() < 3) || parent(&d) != parent(&o) {
            return Err("a copia dos dados precisa ficar ao lado da pasta de saida, na pasta de trabalho do benchmark".into());
        }
        let called = |p: &[String], name: &str| p.last().is_some_and(|w| w == name);
        if !called(&d, "dados") || !called(&o, "saida") {
            return Err("as pastas do benchmark precisam se chamar dados (a copia) e saida".into());
        }
        if let Some(own) = own {
            for taken in [&["favela"][..], &["larp"], &["favela", "data"], &["favela", "dados"], &["larp", "data"], &["larp", "cache"]] {
                let mut theirs = own.clone();
                theirs.extend(taken.iter().map(|w| (*w).to_owned()));
                if d == theirs || o == theirs {
                    return Err("a pasta de dados e a do jogador, nao uma copia".into());
                }
            }
        }
    }
    Ok(())
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// When the cancel was asked for (0: it was not).
static ASKED_MS: AtomicU64 = AtomicU64::new(0);
/// When the runner began to end the run (0: not yet), and with what code.
static ENDS_MS: AtomicU64 = AtomicU64::new(0);
static CODE: AtomicU32 = AtomicU32::new(super::ABORTED);
/// The end under way is the runner's own.
static OURS: AtomicBool = AtomicBool::new(false);

/// How long the runner has to begin the end after a cancel, the title to end after that, and
/// how soon a second Alt+F4 ends the process at once.
const ATTENDED: Duration = Duration::from_secs(10);
const ENDED: Duration = Duration::from_secs(25);
const AGAIN: Duration = Duration::from_secs(2);
/// The runner never started (the title's code is not the build we know): the run is over.
const STARTED: Duration = Duration::from_secs(300);
static RUNNING: AtomicBool = AtomicBool::new(false);

/// The player asked the run to stop (Alt+F4, the window's X).
pub fn cancel_asked() -> bool {
    ASKED_MS.load(Ordering::Acquire) != 0
}

/// Whether a cancel pressed `age` ms before `now`, with the first one at `asked`, is a second one:
/// not the same press come late, through the messages of a window that was busy. Pure.
fn again(now: u64, age: u64, asked: u64) -> bool {
    now.saturating_sub(age) >= asked + AGAIN.as_millis() as u64
}

/// How long ago the message this thread handles now was made, in ms (a thread without messages:
/// very long, so that what it asks is never a second press).
fn message_age() -> u64 {
    use windows_sys::Win32::{System::SystemInformation::GetTickCount, UI::WindowsAndMessaging::GetMessageTime};
    // SAFETY: plain queries.
    u64::from(unsafe { GetTickCount().wrapping_sub(GetMessageTime() as u32) })
}

/// Alt+F4, or the window's close, was asked for `age` ms ago (`why`: for the log).
fn cancel(why: &str, age: u64) {
    let now = now_ms();
    if ASKED_MS.compare_exchange(0, now, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        tracing::info!(target: "larp_gpu::host", "bench: cancel asked ({why})");
        return;
    }
    if again(now, age, ASKED_MS.load(Ordering::Acquire)) {
        tracing::warn!(target: "larp_gpu::host", "bench: cancel asked again ({why}): the process ends now");
        terminate();
    }
}

/// An end of the title was asked for (`lifecycle::end_title`): true if it is a cancel here, and
/// the runner ends the title itself. False outside the player's benchmark and for the runner's own.
pub fn close_asked(why: &str) -> bool {
    if !on() || OURS.load(Ordering::Acquire) {
        return false;
    }
    cancel(why, message_age());
    true
}

/// The runner is there.
pub fn runner_started() {
    RUNNING.store(true, Ordering::Release);
}

/// The run is over and written, with `code`: an end from now on ends with it.
pub fn result_is(code: u32) {
    CODE.store(code, Ordering::Release);
}

/// The runner ends the run with `code` from now on: the next end of the title is its own.
pub fn ending(code: u32) {
    CODE.store(code, Ordering::Release);
    ENDS_MS.store(now_ms(), Ordering::Release);
    OURS.store(true, Ordering::Release);
}

/// Ends the process by force; of a cancelled run that did not get to say so, what it had first.
fn terminate() -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // (Held to the end, so that nothing is written after it; a disk that does not answer is not
    // waited for.)
    let began = Instant::now();
    let words = loop {
        match WORDS.try_lock() {
            Ok(w) => break Some(w),
            Err(std::sync::TryLockError::Poisoned(w)) => break Some(w.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) if began.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(20)),
            Err(std::sync::TryLockError::WouldBlock) => break None,
        }
    };
    if let Some(text) = words.as_ref().and_then(|w| last_words(w, cancel_asked()))
        && let Some(out) = std::env::var_os("LARP_BENCH_OUT").map(PathBuf::from)
    {
        let _ = std::fs::create_dir_all(&out);
        super::write_result(&out, &text);
    }
    // SAFETY: ends this process.
    unsafe { TerminateProcess(GetCurrentProcess(), CODE.load(Ordering::Acquire)) };
    std::process::exit(CODE.load(Ordering::Acquire) as i32)
}

/// What the guard does at a look (times in milliseconds since the start; 0: not yet). Pure.
fn overdue(now: u64, asked: u64, ends: u64) -> bool {
    let past = |from: u64, most: Duration| from != 0 && now.saturating_sub(from) >= most.as_millis() as u64;
    if ends != 0 { past(ends, ENDED) } else { past(asked, ATTENDED) }
}

/// Looks at Alt+F4 itself (a title busy loading reads no message), and ends what does not end.
fn guard() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_F4, VK_MENU};
    let began = Instant::now();
    let mut was = false;
    loop {
        std::thread::sleep(Duration::from_millis(50));
        // SAFETY: plain queries of two keys.
        let down = unsafe { GetAsyncKeyState(i32::from(VK_MENU)) < 0 && GetAsyncKeyState(i32::from(VK_F4)) < 0 } && super::in_front();
        if down && !was {
            cancel("Alt+F4", 0);
        }
        was = down;
        if larp_gpu::bench::closed_early() {
            cancel("start screen closed", 0);
        }
        if overdue(now_ms(), ASKED_MS.load(Ordering::Acquire), ENDS_MS.load(Ordering::Acquire)) {
            tracing::warn!(target: "larp_gpu::host", "bench: the title did not end in time: the process ends now");
            terminate();
        }
        if !RUNNING.load(Ordering::Acquire) && began.elapsed() >= STARTED {
            tracing::error!(target: "larp_gpu::host", "bench: the route never started: this copy of the game is not one the benchmark knows");
            if let Some(out) = std::env::var_os("LARP_BENCH_OUT") {
                unmeasured(Path::new(&out), super::FAILED, "mundo", "a rota nao comecou: esta copia do jogo nao e a que o benchmark conhece");
            }
            CODE.store(super::FAILED, Ordering::Release);
            terminate();
        }
    }
}

/// What the benchmark takes of the window's messages: `Some` answers one. Keys, the mouse, touch
/// and the window's keyboard menu go no further; the window's own X, its moves, the focus and the
/// system's shortcuts are the system's. Raw input goes to the system's own clean-up.
pub fn window_message(hwnd: windows_sys::Win32::Foundation::HWND, message: u32, wparam: usize, lparam: isize) -> Option<isize> {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if !locked() {
        return None;
    }
    match taken(message, wparam, lparam) {
        Take::Pass => None,
        Take::Cancel => {
            cancel("Alt+F4", message_age());
            Some(0)
        }
        Take::Drop => Some(0),
        Take::Cursor => {
            // SAFETY: hides the pointer over the window, on its thread.
            unsafe { wm::SetCursor(std::ptr::null_mut()) };
            Some(1)
        }
        // SAFETY: the system's own handling of a message of this window.
        Take::System => Some(unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Take {
    Pass,
    Drop,
    Cancel,
    Cursor,
    System,
}

/// What becomes of a message. Pure.
fn taken(message: u32, wparam: usize, lparam: isize) -> Take {
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    const F4: usize = 0x73;
    const ALT: isize = 1 << 29;
    const REPEAT: isize = 1 << 30;
    match message {
        wm::WM_SYSKEYDOWN if wparam == F4 && lparam & ALT != 0 => {
            if lparam & REPEAT == 0 { Take::Cancel } else { Take::Drop }
        }
        wm::WM_INPUT => Take::System,
        wm::WM_SETCURSOR if lparam & 0xffff == wm::HTCLIENT as isize => Take::Cursor,
        wm::WM_KEYFIRST..=wm::WM_KEYLAST | wm::WM_MOUSEFIRST..=wm::WM_MOUSELAST => Take::Drop,
        // Touch and pen, the keys of the media and the browser, the right click's menu.
        wm::WM_TOUCH | 0x0245..=0x0257 | wm::WM_APPCOMMAND | wm::WM_CONTEXTMENU => Take::Drop,
        _ => Take::Pass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::route;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;

    #[test]
    fn the_routes_inside_are_the_contracts() {
        for (s, l) in PAIRS {
            contract(s, l);
        }
        let long = route::parse(embedded(LONG).unwrap()).unwrap();
        let of = |w: &str| long.scenes.iter().filter(|s| s.gauges == w).count();
        assert_eq!((of("geral"), of("placa"), of("cpu")), (9, 12, 9));
        // (The wet ground of the rain would stay for the scene after it.)
        assert!(long.scenes.iter().rposition(|s| s.rain.is_some()) == Some(29) && long.scenes.iter().filter(|s| s.rain.is_some()).count() == 1);
        assert!(embedded("docs/bench/favela-curta.json").is_none() && embedded("").is_none());
        assert_eq!(short_scenes(), 6);
        assert_eq!((short_of(LONG), short_of(LONG_V3), short_of(SHORT), short_of("x")), (Some(SHORT), Some(SHORT_V3), None, None));
        assert_eq!((scenes_of(SHORT_V3), scenes_of(LONG)), (6, 0));
    }

    /// Version 3 (22/12): new places only, the city's busiest; the camera moves in some, one place
    /// is seen from more than one angle, day and night, and no scene of version 2 comes back.
    #[test]
    fn the_third_routes_cover_the_city() {
        let short = route::parse(embedded(SHORT_V3).unwrap()).unwrap();
        let long = route::parse(embedded(LONG_V3).unwrap()).unwrap();
        let old = route::parse(embedded(LONG).unwrap()).unwrap();
        let travels = |k: &[route::Key]| k.first().zip(k.last()).is_some_and(|(a, b)| (a.x - b.x).hypot(a.y - b.y) >= 20.0);
        let moving = |r: &route::Route| r.scenes.iter().filter(|s| travels(&s.camera.keys)).count();
        assert!(moving(&short) >= 2 && moving(&long) >= 8, "the camera moves: {} and {}", moving(&short), moving(&long));
        let night = |r: &route::Route| r.scenes.iter().filter(|s| s.clock.is_some_and(|c| c.0 >= 20 || c.0 < 6)).count();
        assert!(night(&short) >= 1 && night(&long) >= 6);
        for w in ["geral", "placa", "cpu"] {
            assert!(short.scenes.iter().any(|s| s.gauges == w) && long.scenes.iter().filter(|s| s.gauges == w).count() >= 6, "{w}");
        }
        // Places: the part of an id before its angle (`_a`, `_b`, `_c`, `_mov`, `_noite`).
        let place = |id: &str| id.split('_').next().unwrap().to_owned();
        let places: std::collections::BTreeSet<String> = long.scenes.iter().map(|s| place(&s.id)).collect();
        assert!(places.len() >= 8, "{places:?}");
        assert!(places.iter().any(|p| long.scenes.iter().filter(|s| place(&s.id) == *p).count() >= 2), "a place seen from more than one angle");
        for s in &long.scenes {
            assert!(!old.scenes.iter().any(|o| o.id == s.id), "{}: a scene of version 2", s.id);
        }
    }

    /// The speed route: one flight cut in four, at 180 km/h all along, the clock by turns.
    #[test]
    fn the_speed_route_flies_at_180_km_h() {
        let r = route::parse(embedded(SPEED).unwrap()).unwrap();
        assert_eq!((r.id.as_str(), r.total_s(), r.scenes.len()), (SPEED, 171.0, 4));
        assert_eq!((short_of(SPEED), scenes_of(SPEED)), (None, 0));
        assert_eq!(r.scenes.iter().map(|s| s.clock.unwrap().0).collect::<Vec<_>>(), [12, 22, 12, 22]);
        let mut end: Option<route::Pose> = None;
        let mut metres = 0.0;
        for s in &r.scenes {
            assert!(s.weather.is_some() && s.rain.is_none() && s.captures == 0 && s.replaces.is_none() && s.anchor.is_none(), "{}", s.id);
            assert_eq!(s.camera.focus, route::Focus::CameraAndPlayer);
            // (Every height is absolute: nothing asked of the title's height map.)
            let (keys, blind) = route::resolve(&s.camera, &mut |_, _| panic!("a height of the map"));
            assert_eq!(blind, 0);
            let begin = route::pose_at(&keys, 0.0);
            if let Some(e) = end {
                assert!((0..3).all(|c| (e.pos[c] - begin.pos[c]).abs() < 0.01), "{}: begins where the one before ends", s.id);
            }
            let mut last = begin;
            for i in 1..=(s.duration_s * 10.0).round() as u32 {
                let p = route::pose_at(&keys, f64::from(i) * 0.1);
                let step = (0..3).map(|c| (p.pos[c] - last.pos[c]).powi(2)).sum::<f32>().sqrt();
                assert!((4.5..=5.5).contains(&step), "{} at {:.1} s: {step} m in 0.1 s", s.id, f64::from(i) * 0.1);
                metres += step;
                last = p;
            }
            end = Some(last);
        }
        assert!((8500.0..8600.0).contains(&metres), "{metres} m");
    }

    fn contract(short: &str, long: &str) {
        let (short, long) = (route::parse(embedded(short).unwrap()).unwrap(), route::parse(embedded(long).unwrap()).unwrap());
        assert_eq!((short.total_s(), short.scenes.len()), (120.0, 6));
        assert_eq!((long.total_s(), long.scenes.len()), (600.0, 30));
        assert_eq!(short.scenes[..], long.scenes[..6], "the long one begins with the short one, the same");
        assert_eq!(scenes_of(&short.id), 6);
        assert!(PAIRS.contains(&(short.id.as_str(), long.id.as_str())));
        assert_eq!(short.revision, long.revision);
        for s in &long.scenes {
            assert_eq!((s.duration_s, s.captures), (20.0, 0), "{}", s.id);
            assert!((25.0..=40.0).contains(&s.settle_s) && (120.0..=150.0).contains(&s.settle_max_s), "{}", s.id);
            // All that could differ from one PC to another is fixed.
            assert!(s.clock.is_some() && s.weather.is_some() && s.replaces.is_none() && s.draws.is_none(), "{}", s.id);
            let d = s.density;
            let all = [d.vehicles, d.random_vehicles, d.parked, d.peds, d.scenario_peds];
            assert!(all == [Some(0.0); 5] || all == [Some(1.0); 5], "{}", s.id);
            assert_eq!(s.gauges == "cpu", all == [Some(1.0); 5], "{}: the processor's scenes are the busy ones", s.id);
            assert_eq!(s.camera.fov, 60.0);
            assert!(!s.name.is_empty() && !s.name_en.is_empty() && s.name_en.is_ascii(), "{}", s.id);
            if let Some(a) = &s.anchor {
                assert!(a.tolerance_m == 1.0 && !a.show, "{}", s.id);
            }
        }
        assert!(short.start.is_none() && !short.game_view && long.world_wait_s == 20.0);
        // (The wet ground of the rain would stay for the scene after it: rain only last.)
        let rain = long.scenes.iter().filter(|s| s.rain.is_some()).count();
        assert!(rain == 0 || long.scenes.iter().rposition(|s| s.rain.is_some()) == Some(29) && rain == 1);
    }

    #[test]
    fn a_route_is_the_same_whatever_its_line_ends() {
        let text = embedded(SHORT).unwrap().replace('\r', "");
        let f = fingerprint(&text);
        assert_eq!(f.len(), 64);
        assert_eq!(fingerprint(&text.replace('\n', "\r\n")), f);
        assert_eq!(fingerprint(&format!("\u{feff}{text}")), f);
        assert_ne!(fingerprint(&text.replacen("13", "14", 1)), f);
        assert_ne!(fingerprint(embedded(LONG).unwrap()), f);
    }

    #[test]
    fn only_a_copy_beside_the_output_is_taken() {
        let own = Path::new(r"C:\Users\x\AppData\Local");
        let ok = |d: &str, o: &str| folders(Some(Path::new(d)), Some(Path::new(o)), Some(own));
        let work = r"C:\Users\x\AppData\Local\FAVELA\benchmark\trabalho";
        assert_eq!(ok(&format!(r"{work}\dados"), &format!(r"{work}\saida")), Ok(()));
        assert!(folders(None, Some(Path::new(work)), Some(own)).is_err());
        assert!(folders(Some(Path::new(work)), None, Some(own)).is_err());
        assert!(ok("dados", "saida").is_err(), "whole paths only");
        // The player's own, by whatever way it is written.
        assert!(ok(r"C:\Users\x\AppData\Local\FAVELA\data", r"C:\Users\x\AppData\Local\FAVELA\saida").is_err());
        assert!(ok(r"C:\Users\x\AppData\Local\favela\benchmark\..\DATA", r"C:\Users\x\AppData\Local\FAVELA\saida").is_err());
        assert!(ok(r"C:\Users\x\AppData\Local\larp\data", r"C:\Users\x\AppData\Local\larp\saida").is_err());
        assert!(ok(r"E:\jogo\data", &format!(r"{work}\saida")).is_err(), "not beside the output");
        assert!(ok(&format!(r"{work}\dados"), &format!(r"{work}\dados\benchmark")).is_err(), "one inside the other");
        assert!(ok(work, work).is_err());
        assert!(ok(r"C:\dados", r"C:\saida").is_err(), "not at the root of a disk");
        // A folder the player chose for the data, and an output put beside it.
        assert!(ok(r"E:\jogo\favela\data", r"E:\jogo\favela\saida").is_err());
        assert!(ok(r"E:\jogo\trabalho\dados", r"E:\jogo\trabalho\saida").is_ok());
        assert!(ok(r"E:\jogo\trabalho\dados", r"E:\jogo\trabalho\data").is_err());
    }

    #[test]
    fn one_press_seen_twice_is_one_cancel() {
        // Seen by the guard at 5,000; its message handled 8 s later by a window that was busy.
        assert!(!again(13_000, 8_000, 5_000));
        assert!(!again(6_900, 0, 5_000), "too soon");
        assert!(again(7_000, 0, 5_000), "pressed again");
        assert!(again(20_000, 1_000, 5_000), "pressed again, its message late too");
        assert!(!again(20_000, u64::MAX, 5_000), "no message at all");
    }

    #[test]
    fn a_run_ended_by_force_still_says_what_it_had() {
        let words = |sealed, so_far: Option<&str>| Words { sealed, so_far: so_far.map(str::to_owned) };
        assert_eq!(last_words(&words(false, Some("medido")), true).as_deref(), Some("medido"));
        assert_eq!(last_words(&words(true, None), true), None, "the run's own last word stays");
        assert_eq!(last_words(&words(false, Some("medido")), false), None, "nobody cancelled");
        let v = larp_gpu::achievements::json::parse(&last_words(&words(false, None), true).unwrap()).expect("JSON");
        assert_eq!(v.get("estado").and_then(|s| s.as_str()), Some("abortado"));
        assert_eq!(v.get("motivo_codigo").and_then(|s| s.as_str()), Some("cancelado"));
        assert_eq!(v.get("codigo_saida").and_then(|s| s.as_f64()), Some(42.0));
        assert_eq!(v.get("validade").and_then(|s| s.get("comparavel")).and_then(|s| s.as_bool()), Some(false));
    }

    #[test]
    fn what_is_typed_and_pointed_goes_nowhere_and_alt_f4_cancels() {
        const ALT: isize = 1 << 29;
        assert_eq!(taken(wm::WM_SYSKEYDOWN, 0x73, ALT), Take::Cancel);
        assert_eq!(taken(wm::WM_SYSKEYDOWN, 0x73, ALT | 1 << 30), Take::Drop, "held: asked once");
        assert_eq!(taken(wm::WM_SYSKEYDOWN, 0x79, 0), Take::Drop, "F10");
        assert_eq!(taken(wm::WM_KEYDOWN, 0x78, 0), Take::Drop, "F9");
        assert_eq!(taken(wm::WM_SYSKEYDOWN, 0x0d, ALT), Take::Drop, "Alt+Enter");
        assert_eq!(taken(wm::WM_KEYDOWN, 0x1b, 0), Take::Drop, "Esc");
        for m in [wm::WM_CHAR, wm::WM_MOUSEMOVE, wm::WM_LBUTTONDOWN, wm::WM_MOUSEWHEEL, wm::WM_XBUTTONDOWN, wm::WM_CONTEXTMENU, wm::WM_APPCOMMAND] {
            assert_eq!(taken(m, 0, 0), Take::Drop, "{m:#x}");
        }
        assert_eq!(taken(wm::WM_INPUT, 0, 0), Take::System);
        for m in [wm::WM_CLOSE, wm::WM_KILLFOCUS, wm::WM_ACTIVATE, wm::WM_SIZE, wm::WM_NCLBUTTONDOWN, wm::WM_SYSCOMMAND, wm::WM_PAINT] {
            assert_eq!(taken(m, 0, 0), Take::Pass, "{m:#x}");
        }
    }

    #[test]
    fn what_does_not_end_in_time_is_ended() {
        assert!(!overdue(1_000_000, 0, 0), "nothing asked");
        assert!(!overdue(10_000, 1_000, 0));
        assert!(overdue(11_000, 1_000, 0), "the runner did not answer in 10 s");
        // Once the runner ends it, the title has its own time.
        assert!(!overdue(25_000, 1_000, 5_000));
        assert!(overdue(30_000, 1_000, 5_000));
        assert!(overdue(30_000, 0, 5_000), "an end without a cancel too");
    }

    #[test]
    fn the_engineering_switches_are_taken_out_and_the_players_stay() {
        for name in ["LARP_BENCH_ALTERNA", "LARP_BENCH_ALTERNA_SEMENTE", "LARP_BENCH_SEM_FOCO", "larp_bench_rot", "LARP_CARD_TIMES_LITE", "LARP_CAPTURE_WORLD", "LARP_PREVIEW_CAPTURE_DIR", "LARP_INPUT_SCRIPT", "FAVELA_ONLINE_HOST", "larp_ds_haptics", "LARP_DS_SPEAKER", "LARP_DUALSENSE"] {
            assert!(stripped(name), "{name}");
        }
        for name in ["LARP_BENCH_ROUTE", "LARP_BENCH_OUT", "LARP_BENCH_PRODUTO", "LARP_BENCH_PAINEL", "LARP_BENCH_RODADA", "LARP_DATA_DIR", "LARP_HOST_RT", "FAVELA_FOTOS_DIR"] {
            assert!(!stripped(name), "{name}");
        }
    }
}
